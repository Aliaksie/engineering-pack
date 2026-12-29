use super::*;
use std::path::PathBuf;

fn package(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("craft-files-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let mut digests = serde_json::Map::new();
    for (path, text) in [
        ("AGENTS.md", "read\nme\n"),
        ("skills/one/SKILL.md", "one\n"),
        ("skills/one/references/a.md", "a\n"),
        ("platform-hooks/hooks.json", "{}\n"),
        (".claude-plugin/plugin.json", "{}\n"),
    ] {
        write(&root, path, text);
        digests.insert(path.into(), json!(craft_engine::hash(text.as_bytes())));
    }
    let record = json!({"formatVersion": 1, "files": digests});
    write(&root, RECORD, &record.to_string());
    write(&root, "support/native-bin/runtime.json", "{}");
    root
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn compared(changed: &[&str], missing: &[&str], extra: &[&str]) -> Value {
    json!({"status": "compared", "changed": changed, "missing": missing, "extra": extra,
        "unreadable": []})
}

#[test]
fn a_changed_a_missing_and_an_added_file_are_each_named() {
    let root = package("differs");
    assert_eq!(package_files(&root), compared(&[], &[], &[]));
    write(&root, "skills/one/SKILL.md", "two\n");
    fs::remove_file(root.join("skills/one/references/a.md")).unwrap();
    write(&root, "skills/one/references/b.md", "b\n");
    write(&root, "commands/run.md", "run\n");
    write(&root, ".claude-plugin/other.json", "{}");
    assert_eq!(
        package_files(&root),
        compared(
            &["skills/one/SKILL.md"],
            &["skills/one/references/a.md"],
            &[
                ".claude-plugin/other.json",
                "commands/run.md",
                "skills/one/references/b.md"
            ]
        )
    );
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn what_a_host_a_desktop_or_a_crlf_checkout_does_is_no_damage() {
    let root = package("kept");
    write(&root, ".in_use/1", "");
    write(&root, "skills/.DS_Store", "x");
    write(&root, "AGENTS.md", "read\r\nme\r\n");
    assert_eq!(package_files(&root), compared(&[], &[], &[]));
    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn a_package_without_a_usable_record_says_so() {
    let root = package("record");
    for text in ["{", r#"{"files": {}}"#, r#"{"files": {"../x": "aa"}}"#] {
        write(&root, RECORD, text);
        assert_eq!(package_files(&root), json!({"status": "unreadable"}));
    }
    fs::remove_file(root.join(RECORD)).unwrap();
    assert_eq!(package_files(&root), json!({"status": "not-recorded"}));
    fs::remove_dir_all(&root).unwrap();
}

#[cfg(unix)]
#[test]
fn a_file_replaced_by_a_link_is_changed_even_to_the_same_content() {
    let root = package("link");
    let kept = root.join("skills/one/kept.md");
    fs::rename(root.join("AGENTS.md"), &kept).unwrap();
    std::os::unix::fs::symlink(&kept, root.join("AGENTS.md")).unwrap();
    assert_eq!(
        package_files(&root),
        compared(&["AGENTS.md"], &[], &["skills/one/kept.md"])
    );
    fs::remove_dir_all(&root).unwrap();
}
