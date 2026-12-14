use super::*;
use serde_json::json;

const DIGEST: &str = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

#[test]
fn a_pin_needs_a_source_and_a_digest_and_takes_a_full_commit() {
    assert_eq!(pin(&json!({})), Ok(None));
    let project = json!({"baseline": {"source": "../team", "digest": DIGEST}});
    assert_eq!(
        pin(&project).unwrap().unwrap(),
        Pin {
            source: "../team",
            revision: None,
            digest: DIGEST
        }
    );
    let commit = "a".repeat(40);
    let git = json!({"baseline": {"source": "git@example.com:team/rules.git", "revision": commit, "digest": DIGEST}});
    assert_eq!(pin(&git).unwrap().unwrap().revision, Some(commit.as_str()));
    for bad in [
        json!({"baseline": {"digest": DIGEST}}),
        json!({"baseline": {"source": " ", "digest": DIGEST}}),
        json!({"baseline": {"source": "../team"}}),
        json!({"baseline": {"source": "../team", "digest": "sha256:ABC"}}),
        json!({"baseline": {"source": "../team", "digest": DIGEST, "revision": "main"}}),
        json!({"baseline": {"source": "../team", "digest": DIGEST, "extra": 1}}),
    ] {
        assert!(pin(&bad).is_err(), "{bad}");
    }
}

#[test]
fn a_source_with_a_token_or_password_is_refused() {
    for source in [
        "https://token@example.com/team/rules.git",
        "https://user:secret@example.com/team/rules.git",
        "ssh://user:secret@example.com/team/rules.git",
    ] {
        let project = json!({"baseline": {"source": source, "digest": DIGEST}});
        assert!(
            pin(&project).unwrap_err().contains("credentials"),
            "{source}"
        );
    }
    for source in [
        "ssh://git@example.com/team/rules.git",
        "git@example.com:team/rules.git",
        "https://example.com/team/rules.git",
        "/srv/team/rules",
    ] {
        let project = json!({"baseline": {"source": source, "digest": DIGEST}});
        assert!(pin(&project).is_ok(), "{source}");
    }
}

#[test]
fn the_digest_covers_names_and_bytes_in_any_order() {
    let a = ("layer.json".to_string(), b"{}".to_vec());
    let b = ("skills/x/SKILL.md".to_string(), b"x".to_vec());
    let base = digest(&[a.clone(), b.clone()]);
    assert!(base.starts_with("sha256:") && base.len() == 71);
    assert_eq!(base, digest(&[b.clone(), a.clone()]));
    assert_ne!(base, digest(std::slice::from_ref(&a)));
    assert_ne!(
        base,
        digest(&[a.clone(), ("skills/y/SKILL.md".into(), b"x".to_vec())])
    );
    assert_ne!(
        base,
        digest(&[a, ("skills/x/SKILL.md".into(), b"y".to_vec())])
    );
}

#[test]
fn a_team_layer_may_ask_or_forbid_but_not_allow() {
    let rules = |outcome: &str| json!({"safety": {"rules": [{"id": "tf", "command": ["terraform"], "outcome": outcome}]}});
    assert!(validate(&rules("ask")).is_ok());
    assert!(validate(&rules("forbid")).is_ok());
    assert!(validate(&rules("allow")).unwrap_err().contains("not allow"));
}

fn content(files: &[(&str, &str)]) -> Content {
    files
        .iter()
        .map(|(path, text)| (path.to_string(), text.as_bytes().to_vec()))
        .collect()
}

const SKILL: &str = "---\nname: team-review\ndescription: Review.\n---\nBody\n";

#[test]
fn content_is_checked_as_the_team_layer_would_read_it() {
    assert!(
        review::check(&content(&[
            ("layer.json", "{}"),
            ("skills/team-review/SKILL.md", SKILL)
        ]))
        .is_ok()
    );
    for (files, reason) in [
        (vec![("layer.json", "{")], "not JSON"),
        (
            vec![("layer.json", r#"{"modules": []}"#)],
            "unknown layer field",
        ),
        (vec![("layer.json", r#"{"future": 1}"#)], "does not know"),
        (
            vec![(
                "layer.json",
                r#"{"safety": {"rules": [{"id": "a", "command": ["rm"], "outcome": "allow"}]}}"#,
            )],
            "not allow",
        ),
        (
            vec![("skills/x.md", "x")],
            "skill folders under skills/ only",
        ),
        (vec![("skills/team-review/run.sh", "x")], "has no SKILL.md"),
        (vec![("skills/Team/SKILL.md", SKILL)], "kebab-case"),
        (vec![("skills/other/SKILL.md", SKILL)], "must name it other"),
        (
            vec![(
                "skills/team-review/SKILL.md",
                "---\nname: team-review\nallowed-tools: Bash(*)\n---\n",
            )],
            "tool permissions (allowed-tools)",
        ),
    ] {
        let error = review::check(&content(&files)).unwrap_err();
        assert!(error.contains(reason), "{files:?}: {error}");
    }
}

#[test]
fn a_review_names_what_an_update_adds_changes_and_removes() {
    let before = content(&[
        (
            "layer.json",
            r#"{"routing": {"debtMarkers": true}, "standards": [
            {"id": "commits", "anchor": "conventional-commits"},
            {"id": "review", "checklist": ["Tests"]}],
          "safety": {"deny": [{"id": "destroy", "command": ["terraform", "destroy"]}]}}"#,
        ),
        ("skills/team-review/SKILL.md", SKILL),
    ]);
    let after = content(&[
        (
            "layer.json",
            r#"{"routing": {"debtMarkers": false}, "standards": [
            {"id": "commits", "anchor": "conventional-commits"},
            {"id": "licenses", "run": {"command": "license-check", "args": ["--strict"]}}],
          "safety": {"rules": [{"id": "deploy", "command": ["kubectl"], "outcome": "ask"}]}}"#,
        ),
        ("skills/team-review/SKILL.md", SKILL),
        (
            "skills/team-release/SKILL.md",
            &SKILL.replace("team-review", "team-release"),
        ),
        ("skills/team-release/scripts/tag.sh", "git tag\n"),
    ]);
    let review = review::review(Some(&before), &after).unwrap();
    assert_eq!(
        review["settings"],
        json!([{"field": "routing.debtMarkers", "change": "changed", "value": false}])
    );
    assert_eq!(
        review["standards"],
        json!([
            {"id": "licenses", "change": "added", "runs": "license-check --strict"},
            {"id": "review", "change": "removed"}
        ])
    );
    assert_eq!(
        review["safety"],
        json!([
            {"list": "safety.rules", "id": "deploy", "change": "added", "outcome": "ask"},
            {"list": "safety.deny", "id": "destroy", "change": "removed"}
        ])
    );
    assert_eq!(
        review["skills"],
        json!([{"name": "team-release", "change": "added", "scripts": ["scripts/tag.sh"]}])
    );
    assert_eq!(review["unchanged"], 2);
    let lines = review::lines(&review).join("\n");
    assert!(
        lines.contains("+ standard licenses (craft check runs: license-check --strict)"),
        "{lines}"
    );
    assert!(
        lines.contains(
            "+ skill team-release (carries scripts, never run on adoption: scripts/tag.sh)"
        ),
        "{lines}"
    );

    // A first adoption adds everything; the same content again changes nothing.
    let first = review::review(None, &after).unwrap();
    assert_eq!(first["skills"].as_array().unwrap().len(), 2);
    let same = review::review(Some(&after), &after).unwrap();
    assert!(review::lines(&same)[0].contains("no change"), "{same}");
}

#[test]
fn sources_and_revisions_are_never_options_for_git() {
    assert!(source("-uhack").is_err());
    assert!(revision("--upload-pack=x").is_err());
    assert!(revision("main").is_ok());
    assert!(git("https://example.com/team.git"));
    assert!(git("git@example.com:team/rules.git"));
    assert!(git("file:///srv/team"));
    assert!(!git("../team-baseline"));
    assert!(!git("/srv/team"));
    assert!(!git("C:\\team"));
}

#[test]
fn team_skill_declarations_join_the_projects_and_lose_to_them() {
    let layer = json!({"routing": {}, "skills": {"declared": [
        {"name": "team-review", "path": "skills/team-review", "replaces": ["craft-review:review-change"]},
        {"name": "team-release", "path": "skills/team-release", "scope": {"paths": ["release/"]}}]}});
    let project = json!({"formatVersion": 1, "skills": {"declared": [
        {"name": "team-release", "path": ".claude/skills/team-release", "scope": {"paths": ["ops/"]}}]}});
    let (joined, rest, names) = declared(&project, &layer).unwrap();
    assert_eq!(names, ["team-review"]);
    assert_eq!(rest, json!({"routing": {}}));
    let declared = joined["skills"]["declared"].as_array().unwrap();
    assert_eq!(declared[0]["path"], ".agents/skills/team-review");
    assert_eq!(declared[1]["path"], ".claude/skills/team-release");
    assert_eq!(declared.len(), 2);

    let modules = json!({"skills": {"declared": [{"name": "x", "path": "skills/x", "scope": {"modules": ["api"]}}]}});
    assert!(
        super::declared(&json!({}), &modules)
            .unwrap_err()
            .contains("scope.modules")
    );
    let elsewhere =
        json!({"skills": {"declared": [{"name": "x", "path": ".claude/skills/x", "scope": {}}]}});
    assert!(
        super::declared(&json!({}), &elsewhere)
            .unwrap_err()
            .contains("skills/<skill>")
    );
}

#[test]
fn copies_are_written_only_over_the_teams_own_earlier_copy() {
    let old = content(&[("skills/a/SKILL.md", "a1"), ("skills/gone/SKILL.md", "g")]);
    let new = content(&[("skills/a/SKILL.md", "a2"), ("skills/b/SKILL.md", "b")]);
    let file = |text: &str| Some(content(&[("SKILL.md", text)]));
    let here = |path: &str| -> std::result::Result<Option<Content>, String> {
        Ok(match path {
            ".agents/skills/a" => file("a1"),
            ".claude/skills/a" => file("edited"),
            ".agents/skills/b" => file("b"),
            ".agents/skills/gone" => file("g"),
            ".claude/skills/gone" => file("edited"),
            _ => None,
        })
    };
    let rows = copies(Some(&old), Some(&new), here).unwrap();
    let action = |path: &str| {
        rows.iter()
            .find(|row| row["path"] == path)
            .map(|row| row["action"].as_str().unwrap().to_string())
            .unwrap()
    };
    assert_eq!(action(".agents/skills/a"), "update");
    assert_eq!(action(".claude/skills/a"), "keep");
    assert_eq!(action(".agents/skills/b"), "current");
    assert_eq!(action(".claude/skills/b"), "copy");
    assert_eq!(action(".agents/skills/gone"), "remove");
    assert_eq!(action(".claude/skills/gone"), "keep");
}

#[test]
fn only_plain_paths_inside_the_baseline_are_content() {
    for path in [
        "layer.json",
        "skills/a/SKILL.md",
        "skills/a/scripts/run.sh",
        "skills/a/.hidden",
    ] {
        assert!(contained(path), "{path}");
    }
    for path in [
        "",
        "skills/a/../../../PWNED",
        "skills/../x",
        "skills/./a",
        "skills//a",
        "/etc/passwd",
        "skills/a/.git/config",
        "skills/a/.GIT/hooks",
        "skills/a\\..\\x",
        "C:/x",
        "skills/a/b:c",
        "skills/a/con",
        "skills/a/NUL.txt",
        "skills/a/com1.md",
        "skills/a/lpt9",
        "skills/a/x.",
        "skills/a/x ",
        "skills/a/\u{1}",
    ] {
        assert!(!contained(path), "{path:?}");
    }
    assert!(
        paths(&content(&[
            ("skills/a/SKILL.md", ""),
            ("skills/a/skill.md", "")
        ]))
        .unwrap_err()
        .contains("only by case")
    );
    let error = review::check(&content(&[("skills/a/../../../PWNED", "x")])).unwrap_err();
    assert!(error.contains("not a plain path"), "{error}");
}
