//! A session the host reopens still holds its conversation, so a resume gives the model only
//! what changed since: not the start text again, nor a step it was shown. Once the context was
//! rebuilt, or whenever Craft cannot tell, everything is given.
mod support;
use serde_json::{Value, json};
use support::Repo;

const IDENTITY: &str = "Craft session (pass as --session";
const SERVICES: &str = "Configured service map";
/// What a start gives in the service map's place once a checkpoint was saved.
const CHECKPOINT: &str = "Checkpoint data";
const STEP: &str = "step: Name the exact diff or revision reviewed";

fn hook_on(host: &str, lifecycle: &str, repo: &Repo, extra: Value) -> String {
    let mut payload = json!({"session_id": "S1", "cwd": repo.path()});
    for (key, value) in extra.as_object().unwrap() {
        payload[key] = value.clone();
    }
    let args: Vec<String> = [
        host,
        lifecycle,
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .map(str::to_owned)
    .to_vec();
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{lifecycle}: {}", wire.stderr);
    if wire.stdout.is_empty() {
        return String::new();
    }
    let output: Value = serde_json::from_str(&wire.stdout).unwrap();
    output["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .or(output["additionalContext"].as_str())
        .unwrap_or_default()
        .to_owned()
}

fn start(repo: &Repo, source: &str) -> String {
    hook_on("claude", "session-start", repo, json!({"source": source}))
}

fn review(repo: &Repo) -> String {
    let prompt = json!({"prompt": "Is this PR safe to merge?"});
    hook_on("claude", "before-prompt", repo, prompt)
}

fn configure(repo: &Repo, command: &str) {
    let settings = json!({"formatVersion": 1, "services": {
        "git": {"provider": "git", "transport": "cli", "command": command}
    }});
    repo.write(".craft/project.json", &settings.to_string());
}

fn project(name: &str) -> Repo {
    let repo = Repo::new(name, &[("src/a.js", "export const a = 1;\n")]);
    configure(&repo, "git-one");
    repo
}

#[test]
fn a_resumed_session_is_given_only_what_changed() {
    for host in ["claude", "codex"] {
        let repo = project(&format!("resume-kept-{host}"));
        let start = |source: &str| hook_on(host, "session-start", &repo, json!({"source": source}));
        let ask = || {
            let prompt = json!({"prompt": "Is this PR safe to merge?"});
            hook_on(host, "before-prompt", &repo, prompt)
        };
        let first = start("startup");
        assert!(
            first.contains(IDENTITY) && first.contains(SERVICES),
            "{first}"
        );
        assert!(ask().contains(STEP));

        assert_eq!(start("resume"), "", "{host}: nothing changed");
        assert!(!ask().contains(STEP), "{host}: the step was shown");

        configure(&repo, "git-two");
        let changed = start("resume");
        assert!(changed.contains("git-two"), "{host}: {changed}");
        assert!(!changed.contains(IDENTITY), "{host}: {changed}");
        // Back to the first text: the model last read the second.
        configure(&repo, "git-one");
        assert!(start("resume").contains("git-one"), "{host}");
        assert_eq!(start("resume"), "", "{host}");
    }
}

#[test]
fn a_rebuilt_or_unknown_context_is_given_everything() {
    let repo = project("resume-rebuilt");
    start(&repo, "startup");
    review(&repo);
    hook_on(
        "claude",
        "before-compact",
        &repo,
        json!({"trigger": "auto"}),
    );
    let restored = hook_on(
        "claude",
        "after-compact",
        &repo,
        json!({"source": "compact"}),
    );
    assert!(restored.contains(IDENTITY), "{restored}");
    assert!(review(&repo).contains(STEP), "a compaction drops the step");
    for source in ["startup", "clear", "a-later-source"] {
        let said = start(&repo, source);
        assert!(
            said.contains(IDENTITY) && said.contains(CHECKPOINT),
            "{source}: {said}"
        );
        assert!(review(&repo).contains(STEP), "{source}");
    }
    // Compacted, and closed before the host restored anything.
    hook_on(
        "claude",
        "before-compact",
        &repo,
        json!({"trigger": "auto"}),
    );
    let reopened = start(&repo, "resume");
    assert!(
        reopened.contains(IDENTITY) && reopened.contains(CHECKPOINT),
        "{reopened}"
    );
}

#[test]
fn a_host_or_record_craft_cannot_rely_on_is_given_everything() {
    // Gemini reports a resume, but nothing shows it keeps what hooks added.
    let repo = project("resume-gemini");
    let start_gemini =
        |source: &str| hook_on("gemini", "session-start", &repo, json!({"source": source}));
    assert!(start_gemini("startup").contains(IDENTITY));
    assert!(start_gemini("resume").contains(IDENTITY));

    let repo = project("resume-unreadable");
    start(&repo, "startup");
    let sessions = std::path::Path::new(repo.path()).join(".craft/state/sessions");
    let record = std::fs::read_dir(&sessions)
        .unwrap()
        .map(|entry| entry.unwrap().path().join("delivered.json"))
        .find(|file| file.is_file())
        .unwrap();
    std::fs::write(&record, "{not json").unwrap();
    assert!(start(&repo, "resume").contains(IDENTITY));
}

#[test]
fn a_resume_after_a_finished_turn_says_only_what_changed_in_the_tree_or_the_rules() {
    let standards = |rule: &str| {
        let standard = json!({"id": "naming", "summary": rule, "checklist": [rule]});
        json!({"formatVersion": 1, "standards": [standard]}).to_string()
    };
    let repo = Repo::new(
        "resume-turn",
        &[
            ("src/a.js", "export const a = 1;\n"),
            (".craft/project.json", &standards("Use short names")),
        ],
    );
    start(&repo, "startup");
    assert!(review(&repo).contains("- naming"));
    hook_on("claude", "turn-end", &repo, json!({}));
    assert_eq!(
        start(&repo, "resume"),
        "",
        "the tree is as the turn left it"
    );

    // Someone changed the tree while the session was closed.
    repo.write("src/a.js", "export const a = 2;\n");
    let moved = start(&repo, "resume");
    assert!(
        moved.contains(CHECKPOINT) && !moved.contains("still in force"),
        "{moved}"
    );
    hook_on("claude", "turn-end", &repo, json!({}));

    repo.write(".craft/project.json", &standards("Use full names"));
    hook_on("claude", "turn-end", &repo, json!({}));
    let ruled = start(&repo, "resume");
    assert!(ruled.contains("Use full names"), "{ruled}");
    assert!(!ruled.contains(CHECKPOINT), "{ruled}");
    assert_eq!(start(&repo, "resume"), "");
}

#[test]
fn a_standard_a_cut_hint_left_out_comes_back_on_resume() {
    let standards: Vec<Value> = ["alpha", "beta", "gamma", "omega"]
        .iter()
        .map(|id| {
            let rules: Vec<String> = (0..16)
                .map(|n| format!("{id} rule {n} {}", "says more ".repeat(17)))
                .collect();
            json!({"id": id, "summary": id, "checklist": rules})
        })
        .collect();
    let settings = json!({"formatVersion": 1, "standards": standards}).to_string();
    let repo = Repo::new("resume-cut", &[(".craft/project.json", &settings)]);
    start(&repo, "startup");
    assert!(!review(&repo).contains("omega rule 11"), "the hint is cut");
    assert!(
        start(&repo, "resume").contains("alpha rule 0"),
        "cut standards are not held"
    );
}

#[test]
fn a_step_stays_shown_where_a_start_says_nothing() {
    let settings = json!({"formatVersion": 1, "checkpoint": {"enabled": false}}).to_string();
    let repo = Repo::new("resume-quiet", &[(".craft/project.json", &settings)]);
    assert_eq!(start(&repo, "startup"), "");
    assert!(review(&repo).contains(STEP));
    start(&repo, "resume");
    assert!(!review(&repo).contains(STEP));
    start(&repo, "clear");
    assert!(review(&repo).contains(STEP));
}

#[test]
fn standards_reverted_after_a_cut_hint_showed_new_ones_come_back_on_resume() {
    let settings = |word: &str, rules: usize| {
        let standards: Vec<Value> = ["alpha", "beta", "gamma", "omega"]
            .iter()
            .map(|id| {
                let rules: Vec<String> = (0..rules)
                    .map(|n| format!("{id} rule {n} {}", word.repeat(17)))
                    .collect();
                json!({"id": id, "summary": id, "checklist": rules})
            })
            .collect();
        json!({"formatVersion": 1, "standards": standards}).to_string()
    };
    let repo = Repo::new(
        "resume-revert",
        &[(".craft/project.json", &settings("old text ", 2))],
    );
    start(&repo, "startup");
    assert!(review(&repo).contains("omega rule 1 old text"));
    assert_eq!(start(&repo, "resume"), "");
    repo.write(".craft/project.json", &settings("new text ", 16));
    let hint = review(&repo);
    assert!(hint.contains("alpha rule 0 new text") && !hint.contains("omega rule 15"));
    repo.write(".craft/project.json", &settings("old text ", 2));
    assert!(start(&repo, "resume").contains("alpha rule 0 old text"));
}
