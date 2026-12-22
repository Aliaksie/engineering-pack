use super::*;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

const SESSION: &str = "change-record-session";

struct Repo(PathBuf);

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args([
            "-c",
            "user.name=Craft Test",
            "-c",
            "user.email=craft@example.invalid",
        ])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(status.status.success(), "git {args:?}: {status:?}");
}

/// A committed repository holding `src/lib.rs`, and the stop review's record of the commit
/// the session began on.
fn repo() -> Repo {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "craft-change-record-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let root = std::fs::canonicalize(&dir).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join(".gitignore"), ".craft/\n").unwrap();
    std::fs::write(root.join("src/lib.rs"), "pub fn one() {}\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "start"]);
    let head = Reading::of(&root).head(&root).unwrap().unwrap();
    write(
        &root,
        STOP_REVIEW,
        &json!({"formatVersion": 1, "head": head, "files": {}}),
    );
    Repo(root)
}

fn write(root: &Path, name: &str, value: &Value) {
    let file = state::file(root, name, true, Some(SESSION)).unwrap();
    state::write(&file, value, 1_048_576, false).unwrap();
}

/// A project declaring one check `lint` over `src`, run at commit.
fn settings() -> Value {
    json!({"standards": [{"id": "lint", "level": "check", "summary": "Lint",
        "scope": {"paths": ["src"]}, "run": {"command": "true", "stage": "commit"}}]})
}

/// The session's check history with one run of `lint` that `result` on the tree now.
fn ran(root: &Path, result: &str) {
    let source = crate::test_runs::source(&Reading::of(root), None).unwrap();
    let (content, _) = crate::test_runs::content(&Reading::of(root), None).unwrap();
    let report = json!({"at": "2026-12-09T08:00:00Z", "stage": "commit", "result": result,
        "source": source, "content": content, "checks": [{"id": "lint", "result": result}], "skipped": [], "left": []});
    write(
        root,
        "check-runs.json",
        &checks::recorded(&Value::Null, &report),
    );
}

fn lint(root: &Path) -> String {
    let record = build(root, &settings(), SESSION, Known::default()).unwrap();
    let steps = record["steps"].as_array().unwrap();
    let step = steps
        .iter()
        .find(|step| step["id"] == "check:lint")
        .unwrap_or_else(|| panic!("no lint step in {record}"));
    step["state"].as_str().unwrap().to_owned()
}

fn edit(root: &Path, text: &str) {
    std::fs::write(root.join("src/lib.rs"), text).unwrap();
}

#[test]
fn a_project_without_declarations_requires_nothing_of_a_change() {
    let repo = repo();
    edit(&repo.0, "pub fn two() {}\n");
    let record = build(&repo.0, &json!({}), SESSION, Known::default()).unwrap();
    assert_eq!(record["steps"], json!([]));
    assert_eq!(record["quiet"], true);
    assert_eq!(record["unread"], json!([]));
    assert!(record["source"].is_string());
}

#[test]
fn a_declared_check_is_missing_until_it_runs_and_stale_once_the_tree_moves() {
    let repo = repo();
    edit(&repo.0, "pub fn two() {}\n");
    assert_eq!(lint(&repo.0), "missing");
    ran(&repo.0, "passed");
    assert_eq!(lint(&repo.0), "satisfied");
    edit(&repo.0, "pub fn three() {}\n");
    assert_eq!(lint(&repo.0), "stale");
}

#[test]
fn a_whole_tree_commit_keeps_the_check_current_and_still_required() {
    let repo = repo();
    edit(&repo.0, "pub fn two() {}\n");
    ran(&repo.0, "passed");
    git(&repo.0, &["add", "-A"]);
    commit_started(&repo.0, SESSION).unwrap();
    git(&repo.0, &["commit", "-q", "-m", "two"]);
    commit_made(&repo.0, SESSION).unwrap();
    // The committed file is still the session's change, and the run still stands for it.
    assert_eq!(lint(&repo.0), "satisfied");
    edit(&repo.0, "pub fn three() {}\n");
    assert_eq!(lint(&repo.0), "stale");
}

#[test]
fn a_commit_of_part_of_the_tree_carries_nothing() {
    let repo = repo();
    edit(&repo.0, "pub fn two() {}\n");
    std::fs::write(repo.0.join("src/other.rs"), "pub fn other() {}\n").unwrap();
    ran(&repo.0, "passed");
    git(&repo.0, &["add", "src/lib.rs"]);
    commit_started(&repo.0, SESSION).unwrap();
    git(&repo.0, &["commit", "-q", "-m", "part"]);
    commit_made(&repo.0, SESSION).unwrap();
    assert_eq!(lint(&repo.0), "stale");
    let carried = read_record(
        &carried_file(&repo.0, SESSION, false).unwrap(),
        CARRIED_BYTES,
    );
    assert_eq!(carried.unwrap()["links"], json!([]));
}

#[test]
fn a_failed_commit_links_nothing() {
    let repo = repo();
    edit(&repo.0, "pub fn two() {}\n");
    ran(&repo.0, "passed");
    git(&repo.0, &["add", "-A"]);
    commit_started(&repo.0, SESSION).unwrap();
    // No commit happened: the tree is still uncommitted.
    commit_made(&repo.0, SESSION).unwrap();
    let carried = read_record(
        &carried_file(&repo.0, SESSION, false).unwrap(),
        CARRIED_BYTES,
    );
    assert_eq!(carried.unwrap()["links"], json!([]));
    assert_eq!(lint(&repo.0), "satisfied");
}

#[test]
fn a_session_without_runs_writes_nothing_at_a_commit() {
    let repo = repo();
    edit(&repo.0, "pub fn two() {}\n");
    git(&repo.0, &["add", "-A"]);
    commit_started(&repo.0, SESSION).unwrap();
    git(&repo.0, &["commit", "-q", "-m", "two"]);
    commit_made(&repo.0, SESSION).unwrap();
    assert!(!carried_file(&repo.0, SESSION, false).unwrap().exists());
}

#[test]
fn an_unreadable_check_history_is_named_and_leaves_the_check_unknown() {
    let repo = repo();
    edit(&repo.0, "pub fn two() {}\n");
    let file = state::file(&repo.0, "check-runs.json", true, Some(SESSION)).unwrap();
    std::fs::write(&file, "{not json").unwrap();
    let record = build(&repo.0, &settings(), SESSION, Known::default()).unwrap();
    assert_eq!(record["unread"], json!(["check-runs"]));
    assert_eq!(lint(&repo.0), "unknown");
}

#[test]
fn a_plan_first_ticket_without_an_approval_requires_one() {
    let repo = repo();
    write(
        &repo.0,
        "ticket.json",
        &json!({"formatVersion": 1, "ticket": "T-1",
        "delivery": "plan", "acceptedAt": 1, "hooksSeen": true}),
    );
    let record = build(&repo.0, &json!({}), SESSION, Known::default()).unwrap();
    assert_eq!(record["steps"][0]["id"], "approval:plan");
    assert_eq!(record["steps"][0]["state"], "missing");
    assert_eq!(record["quiet"], false);
}

#[test]
fn staging_the_checked_files_leaves_the_check_current() {
    let repo = repo();
    edit(&repo.0, "pub fn two() {}\n");
    ran(&repo.0, "passed");
    git(&repo.0, &["add", "-A"]);
    assert_eq!(lint(&repo.0), "satisfied");
}

/// A project whose `public-text` review checklist covers `src`.
fn reviewed_settings() -> Value {
    json!({"standards": [{"id": "public-text", "level": "review", "summary": "No plan words",
        "scope": {"paths": ["src"]}, "checklist": ["No backlog ids"]}]})
}

fn review_state(root: &Path) -> String {
    let record = build(root, &reviewed_settings(), SESSION, Known::default()).unwrap();
    let step = record["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["id"] == "review:public-text")
        .unwrap_or_else(|| panic!("no review step in {record}"))
        .clone();
    step["state"].as_str().unwrap().to_owned()
}

fn reviewed(root: &Path, recommendation: &str) {
    let head = Reading::of(root).head(root).unwrap().unwrap();
    let snapshot = json!({"baseSha": head, "headSha": head});
    let verdict = json!({"recommendation": recommendation, "findings": 0});
    record_review(root, SESSION, &snapshot, &verdict, "2026-12-09T08:00:00Z").unwrap();
}

#[test]
fn a_review_of_the_committed_change_satisfies_its_checklist_until_the_change_moves() {
    let repo = repo();
    edit(&repo.0, "pub fn two() {}\n");
    git(&repo.0, &["commit", "-q", "-am", "two"]);
    assert_eq!(review_state(&repo.0), "missing");
    reviewed(&repo.0, "approve");
    assert_eq!(review_state(&repo.0), "satisfied");
    // An edit the review never saw, then a commit past the reviewed head.
    edit(&repo.0, "pub fn three() {}\n");
    assert_eq!(review_state(&repo.0), "stale");
    git(&repo.0, &["commit", "-q", "-am", "three"]);
    assert_eq!(review_state(&repo.0), "stale");
    reviewed(&repo.0, "request-changes");
    assert_eq!(review_state(&repo.0), "failed");
}

#[test]
fn a_session_keeps_its_newest_reviews_only() {
    let repo = repo();
    for _ in 0..KEPT_REVIEWS + 2 {
        reviewed(&repo.0, "approve");
    }
    let saved = read_record(
        &reviews_file(&repo.0, SESSION, false).unwrap(),
        REVIEWS_BYTES,
    );
    assert_eq!(
        saved.unwrap()["results"].as_array().unwrap().len(),
        KEPT_REVIEWS
    );
}
