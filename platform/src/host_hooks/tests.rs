use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(0);

const HOOK: &str = "CRAFT_HOOK_FAILURE=closed '/b/support/craft' hook claude before-tool --package craft-delivery --handler observe --scope any";

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "craft-host-hooks-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(state::canonical_root(&path).unwrap())
    }
    fn file(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }
    fn json(&self, relative: &str) -> Value {
        serde_json::from_slice(&fs::read(self.file(relative)).unwrap()).unwrap()
    }
    fn put(&self, relative: &str, value: &Value) {
        let file = self.file(relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, value.to_string()).unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const LOCAL: &str = ".claude/settings.local.json";

#[test]
fn claude_adds_a_blocking_hook_keeping_every_other_key_and_hook() {
    let fixture = Fixture::new();
    let theirs = json!({"hooks": [{"type": "command", "command": "lint"}]});
    fixture.put(
        LOCAL,
        &json!({"permissions": {"deny": ["Read(**/.env)"]}, "hooks": {
            "PreToolUse": [theirs], "Stop": [{"hooks": [{"type": "command", "command": "x"}]}]}}),
    );
    let written = claude(&fixture.0, HOOK, None).unwrap();
    assert_eq!(written["status"], "written");
    let settings = fixture.json(LOCAL);
    assert_eq!(settings["permissions"]["deny"], json!(["Read(**/.env)"]));
    assert_eq!(settings["hooks"]["Stop"][0]["hooks"][0]["command"], "x");
    assert_eq!(settings["hooks"]["PreToolUse"][0], theirs);
    assert_eq!(
        settings["hooks"]["PreToolUse"][1],
        json!({"hooks": [{"type": "command", "command": HOOK, "onFailure": "block"}]})
    );
    // A second run finds it and writes nothing.
    assert_eq!(
        claude(&fixture.0, HOOK, None).unwrap()["status"],
        "already-configured"
    );
    assert_eq!(fixture.json(LOCAL), settings);
}

#[test]
fn claude_creates_the_local_settings_and_repoints_an_earlier_install() {
    let fixture = Fixture::new();
    assert_eq!(claude(&fixture.0, HOOK, None).unwrap()["status"], "written");
    let upgraded = HOOK.replace("/b/", "/c/");
    assert_eq!(
        claude(&fixture.0, &upgraded, None).unwrap()["status"],
        "written"
    );
    let groups = &fixture.json(LOCAL)["hooks"]["PreToolUse"];
    assert_eq!(groups.as_array().unwrap().len(), 1);
    assert_eq!(groups[0]["hooks"][0]["command"], upgraded);
}

#[test]
fn claude_also_blocks_a_loading_skills_command_and_adds_it_to_an_earlier_setup() {
    let fixture = Fixture::new();
    claude(&fixture.0, HOOK, None).unwrap();
    let skill = HOOK.replace("before-tool", "before-skill-command");
    let written = claude(&fixture.0, HOOK, Some(&skill)).unwrap();
    assert_eq!(written["status"], "written");
    let hooks = fixture.json(LOCAL)["hooks"].clone();
    assert_eq!(hooks["PreToolUse"].as_array().unwrap().len(), 1);
    assert_eq!(
        hooks["PreSkillShellCommand"],
        json!([{"matcher": "Bash|PowerShell",
            "hooks": [{"type": "command", "command": skill, "onFailure": "block"}]}])
    );
    // After an upgrade both are pointed at the new install.
    let moved = |command: &str| command.replace("/b/", "/c/");
    claude(&fixture.0, &moved(HOOK), Some(&moved(&skill))).unwrap();
    let hooks = fixture.json(LOCAL)["hooks"].clone();
    for (event, command) in [("PreToolUse", HOOK), ("PreSkillShellCommand", &skill)] {
        let groups = hooks[event].as_array().unwrap();
        assert_eq!(groups.len(), 1, "{event}");
        assert_eq!(groups[0]["hooks"][0]["command"], moved(command));
    }
}

#[test]
fn claude_refuses_settings_of_another_shape_unchanged() {
    let fixture = Fixture::new();
    let odd = json!({"hooks": {"PreToolUse": {"not": "a list"}}});
    fixture.put(LOCAL, &odd);
    let error = claude(&fixture.0, HOOK, None).unwrap_err().to_string();
    assert!(error.contains("hooks.PreToolUse"), "{error}");
    assert_eq!(fixture.json(LOCAL), odd);
}

#[cfg(unix)]
#[test]
fn claude_refuses_a_symlinked_settings_directory() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.file("elsewhere")).unwrap();
    std::os::unix::fs::symlink(fixture.file("elsewhere"), fixture.file(".claude")).unwrap();
    assert!(claude(&fixture.0, HOOK, None).is_err());
    assert!(!fixture.file("elsewhere/settings.local.json").exists());
}

const CURSOR: &str = ".cursor/hooks.json";

fn cursor_hook(handler: &str) -> String {
    format!(
        "r=\"./packages/craft-delivery\"; case x in *) b= ;; esac; exec \"$r/support/craft\" hook cursor before-tool --package craft-delivery --handler {handler} --scope any"
    )
}

#[test]
fn cursor_marks_only_crafts_before_tool_entries() {
    let fixture = Fixture::new();
    let theirs = json!({"command": "./lint.sh"});
    fixture.put(
        CURSOR,
        &json!({"version": 1, "hooks": {
            "preToolUse": [{"command": cursor_hook("deliver")}, theirs, {"command": cursor_hook("observe")}],
            "stop": [{"command": "r=\"./packages/craft-delivery\"; x hook cursor turn-end "}]}}),
    );
    let written = cursor(&fixture.0).unwrap();
    assert_eq!(written["status"], "written");
    assert_eq!(written["entries"], 2);
    let hooks = fixture.json(CURSOR);
    let list = &hooks["hooks"]["preToolUse"];
    for index in [0, 2] {
        assert_eq!(list[index]["failClosed"], true);
        let command = list[index]["command"].as_str().unwrap();
        assert!(
            command.starts_with(
                "r=\"./packages/craft-delivery\"; export CRAFT_HOOK_FAILURE=closed; case x"
            ),
            "{command}"
        );
    }
    assert_eq!(list[1], theirs);
    assert!(hooks["hooks"]["stop"][0].get("failClosed").is_none());
    assert_eq!(cursor(&fixture.0).unwrap()["status"], "already-configured");
    assert_eq!(fixture.json(CURSOR), hooks);
}

#[test]
fn cursor_without_crafts_hooks_writes_nothing() {
    let fixture = Fixture::new();
    assert!(
        cursor(&fixture.0)
            .unwrap_err()
            .to_string()
            .contains("install")
    );
    assert!(!fixture.file(CURSOR).exists());
    let theirs = json!({"version": 1, "hooks": {"preToolUse": [{"command": "./lint.sh"}]}});
    fixture.put(CURSOR, &theirs);
    assert!(cursor(&fixture.0).is_err());
    assert_eq!(fixture.json(CURSOR), theirs);
}
