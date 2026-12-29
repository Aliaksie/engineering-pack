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
        "source": source, "content": content, "checks": [{"id": "lint", "result": result, "leftOut": {"count": 0, "files": []}}],
        "skipped": [], "left": []});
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

fn revision(root: &Path, name: &str) -> String {
    let output = Command::new("git")
        .args(["rev-parse", name])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{name}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// Keep a review of `base..head` as `review-prepare` in `at` and `review-check` in `root` do.
fn reviewed_in(root: &Path, at: &Path, range: (&str, &str), review: &Value) -> reviews::Kept {
    let compared = craft_platform::repository::comparison::compare(at, range.0, range.1).unwrap();
    let checkout = craft_platform::repository::comparison::checkout(at).unwrap();
    let snapshot = json!({"baseSha": compared.base, "headSha": compared.head,
        "mergeBase": compared.merge_base,
        "checkout": {"id": checkout.id, "folder": checkout.folder}});
    let verdict = json!({"recommendation": review["recommendation"],
        "findings": review["findings"].as_array().map_or(0, Vec::len)});
    let returned = Returned {
        snapshot: &snapshot,
        review,
        verdict: &verdict,
        at: "2026-12-09T08:00:00Z",
    };
    record_review(root, SESSION, &returned).unwrap()
}

/// A review of everything since the first commit of `root`.
fn reviewed(root: &Path, recommendation: &str) {
    let first = Command::new("git")
        .args(["rev-list", "--max-parents=0", "HEAD"])
        .current_dir(root)
        .output()
        .unwrap();
    let first = String::from_utf8(first.stdout).unwrap();
    let review = json!({"recommendation": recommendation, "findings": []});
    reviewed_in(root, root, (first.trim(), "HEAD"), &review);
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

fn approve(resolved: &[&str]) -> Value {
    json!({"recommendation": "approve", "findings": [], "resolved": resolved})
}

#[test]
fn a_review_of_part_of_the_change_leaves_its_checklist_open() {
    let repo = repo();
    let root = &repo.0;
    for text in ["pub fn two() {}\n", "pub fn three() {}\n"] {
        edit(root, text);
        git(root, &["commit", "-q", "-am", "next"]);
    }
    let kept = reviewed_in(root, root, ("HEAD", "HEAD"), &approve(&[]));
    assert_eq!(kept.covers, "part");
    assert_eq!(review_state(root), "missing");
    let kept = reviewed_in(root, root, ("HEAD~1", "HEAD"), &approve(&[]));
    assert_eq!(kept.covers, "part");
    assert_eq!(review_state(root), "missing");
    // A folder of the change, and a branch with no history in common.
    let kept = reviewed_in(root, &root.join("src"), ("HEAD~2", "HEAD"), &approve(&[]));
    assert_eq!(kept.covers, "part");
    assert_eq!(review_state(root), "missing");
    git(root, &["checkout", "-q", "--orphan", "unrelated"]);
    git(root, &["commit", "-q", "-m", "unrelated"]);
    edit(root, "pub fn other() {}\n");
    git(root, &["commit", "-q", "-am", "unrelated too"]);
    git(root, &["checkout", "-q", "main"]);
    let unrelated = ("unrelated~1", "unrelated");
    let kept = reviewed_in(root, root, unrelated, &approve(&[]));
    assert_eq!(kept.covers, "part");
    assert_eq!(review_state(root), "missing");
    let kept = reviewed_in(root, root, ("HEAD~2", "HEAD"), &approve(&[]));
    assert_eq!(kept.covers, "whole");
    assert_eq!(review_state(root), "satisfied");
}

#[test]
fn a_review_craft_cannot_compare_is_unknown() {
    let repo = repo();
    let root = &repo.0;
    // The commit the session began on is not in this repository.
    write(
        root,
        STOP_REVIEW,
        &json!({"formatVersion": 1, "head": "a".repeat(40), "files": {}}),
    );
    edit(root, "pub fn two() {}\n");
    git(root, &["commit", "-q", "-am", "two"]);
    let kept = reviewed_in(root, root, ("HEAD~1", "HEAD"), &approve(&[]));
    assert_eq!(kept.covers, "unknown");
    let known = Known {
        intent: None,
        reviewed: vec![json!({"id": "public-text"})],
    };
    let record = build(root, &reviewed_settings(), SESSION, known).unwrap();
    assert_eq!(record["steps"][0]["state"], "unknown", "{record}");
}

#[test]
fn requested_changes_stay_open_until_a_review_of_the_whole_change_names_them() {
    let repo = repo();
    let root = &repo.0;
    edit(root, "pub fn two() {}\n");
    git(root, &["commit", "-q", "-am", "two"]);
    let asked = json!({"recommendation": "request-changes", "findings": [{"id": "F1"}]});
    let kept = reviewed_in(root, root, ("HEAD~1", "HEAD"), &asked);
    assert_eq!(kept.open, [json!("F1")]);
    assert_eq!(review_state(root), "failed");
    edit(root, "pub fn three() {}\n");
    git(root, &["commit", "-q", "-am", "three"]);
    // The fix alone, then all of it without a word on the finding.
    let kept = reviewed_in(root, root, ("HEAD~1", "HEAD"), &approve(&["F1"]));
    assert_eq!(kept.open, [json!("F1")]);
    assert_eq!(review_state(root), "failed");
    let kept = reviewed_in(root, root, ("HEAD~2", "HEAD"), &approve(&[]));
    assert_eq!(kept.open, [json!("F1")]);
    assert_eq!(review_state(root), "failed");
    let kept = reviewed_in(root, root, ("HEAD~2", "HEAD"), &approve(&["F1"]));
    assert!(kept.open.is_empty());
    assert_eq!(review_state(root), "satisfied");
}

#[test]
fn a_review_counts_for_the_repository_it_was_prepared_in() {
    let repo = repo();
    let root = &repo.0;
    // Two member repositories on the same commit, each changed by the same commit since.
    let (one, two) = (root.join("one"), root.join("two"));
    std::fs::create_dir(&one).unwrap();
    git(&one, &["init", "-q", "-b", "main"]);
    std::fs::write(one.join("a.rs"), "pub fn a() {}\n").unwrap();
    git(&one, &["add", "-A"]);
    git(&one, &["commit", "-q", "-m", "start"]);
    let start = revision(&one, "HEAD");
    std::fs::write(one.join("a.rs"), "pub fn b() {}\n").unwrap();
    git(&one, &["commit", "-q", "-am", "next"]);
    git(root, &["clone", "-q", "one", "two"]);
    assert_eq!(revision(&one, "HEAD"), revision(&two, "HEAD"));
    write(
        root,
        STOP_REVIEW,
        &json!({"formatVersion": 1, "heads": {"one": start, "two": start}, "files": {}}),
    );
    let selected = json!(["one", "two"]);
    let state = || {
        let saved =
            read_record(&reviews_file(root, SESSION, false).unwrap(), REVIEWS_BYTES).unwrap();
        let found = reviews::repositories(
            &Reading::of(root),
            SESSION,
            Some(&selected),
            &items(&saved["results"]),
            &|_| vec![json!("public-text")],
        )
        .unwrap();
        let record = change_record::record(&json!({"reviews": {
            "standards": [{"id": "public-text"}], "repositories": found,
            "results": saved["results"], "open": saved["open"]}}));
        record["steps"][0].clone()
    };
    reviewed_in(root, &one, ("HEAD~1", "HEAD"), &approve(&[]));
    let step = state();
    assert_eq!(step["state"], "missing", "{step}");
    assert_eq!(
        step["repositories"],
        json!([{"path": "one", "state": "satisfied"}, {"path": "two", "state": "missing"}])
    );
    reviewed_in(root, &two, ("HEAD~1", "HEAD"), &approve(&[]));
    assert_eq!(state()["state"], "satisfied");
    std::fs::write(two.join("a.rs"), "pub fn c() {}\n").unwrap();
    git(&two, &["commit", "-q", "-am", "later"]);
    assert_eq!(state()["state"], "stale");
}

#[test]
fn a_review_kept_by_an_earlier_release_is_read_and_does_not_count() {
    let repo = repo();
    let root = &repo.0;
    let start = revision(root, "HEAD");
    edit(root, "pub fn two() {}\n");
    git(root, &["commit", "-q", "-am", "two"]);
    write(
        root,
        "reviews.json",
        &json!({"formatVersion": 1, "results": [{"baseSha": start, "headSha": revision(root, "HEAD"),
            "recommendation": "approve", "findings": 0, "at": "2026-12-09T08:00:00Z"}]}),
    );
    assert_eq!(review_state(root), "unknown");
    reviewed(root, "approve");
    assert_eq!(review_state(root), "satisfied");
}

#[test]
fn a_session_keeps_its_newest_reviews_only() {
    let repo = repo();
    let kept = change_record::reviews::KEPT;
    for _ in 0..kept + 2 {
        reviewed(&repo.0, "approve");
    }
    let saved = read_record(
        &reviews_file(&repo.0, SESSION, false).unwrap(),
        REVIEWS_BYTES,
    );
    assert_eq!(saved.unwrap()["results"].as_array().unwrap().len(), kept);
}
