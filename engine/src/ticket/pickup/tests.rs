use super::*;
use serde_json::json;

fn ids(command: &str) -> Option<Vec<String>> {
    reads(command)
}

#[test]
fn one_issue_read_is_a_pickup_whatever_tool_reads_it() {
    for (command, id) in [
        ("gh issue view 371 -R acme/shop --json title,body", "371"),
        ("gh issue view --json body '#371'", "371"),
        ("gh -R acme/shop issue view 371", "371"),
        (
            "cd /repo; gh issue view https://github.com/acme/shop/issues/371",
            "371",
        ),
        ("gh api repos/acme/shop/issues/371 --jq .body", "371"),
        ("glab issue view 12 --output json", "12"),
        ("glab api projects/acme%2Fshop/issues/12", "12"),
        ("acli jira workitem view SHOP-12 --json", "SHOP-12"),
        ("jira issue view SHOP-12", "SHOP-12"),
        ("az boards work-item show --id 7", "7"),
        ("timeout 30 gh issue view 371", "371"),
        ("nice -n 5 gh issue view 371", "371"),
        ("gh issue develop 371 --checkout", "371"),
        (
            "gh api graphql -f 'query=query($number:Int!){repository{issue(number:$number){title}}}' -F number=371",
            "371",
        ),
    ] {
        assert_eq!(ids(command), Some(vec![id.to_owned()]), "{command}");
    }
}

#[test]
fn issues_read_in_a_loop_are_a_pickup_with_no_id() {
    // The reads the sessions that were never asked made.
    let command = "for i in 371 381 390 399; do echo \"=== $i\"; gh issue view $i -R acme/shop --json title,body,comments -q '.title,.body'; done";
    assert_eq!(ids(command), Some(Vec::new()));
}

#[test]
fn lists_searches_writes_and_quoted_text_pick_nothing() {
    for command in [
        "gh issue list -R acme/shop --milestone v0.1.0 --state all",
        "gh api 'repos/acme/shop/issues?milestone=4&state=all'",
        "gh api repos/acme/shop/milestones/4 --jq .title",
        "gh api repos/acme/shop/issues/12/comments",
        "gh api -X PATCH repos/acme/shop/issues/12 -f state=closed",
        "gh issue create --title x --body y",
        "gh issue comment 12 --body done",
        "gh pr view 408 --json body",
        "acli jira workitem search --jql=project=SHOP",
        "echo 'gh issue view 12'",
        "cat > notes.md <<'E'\ngh issue view 12\nE",
    ] {
        assert_eq!(ids(command), None, "{command}");
    }
}

#[test]
fn a_trackers_mcp_tool_reads_one_issue() {
    let read = |tool: &str, input| tool_read(tool, &input);
    assert_eq!(
        read("mcp__github__issue_read", json!({"issue_number": 371})),
        Some("371".into())
    );
    assert_eq!(
        read(
            "mcp__atlassian__getJiraIssue",
            json!({"issueIdOrKey": "SHOP-12"})
        ),
        Some("SHOP-12".into())
    );
    assert_eq!(
        read("jira_get_issue", json!({"issue_key": "SHOP-12"})),
        Some("SHOP-12".into())
    );
    assert_eq!(
        read("mcp__gitlab__get_issue", json!({})),
        Some(String::new())
    );
    for other in [
        "mcp__github__list_issues",
        "mcp__github__search_issues",
        "Read",
        "createIssue",
    ] {
        assert_eq!(read(other, json!({"id": 1})), None, "{other}");
    }
}

#[test]
fn a_new_branch_or_worktree_starts_work_and_a_detached_copy_does_not() {
    for (subcommand, rest) in [
        ("switch", &["-c", "fix/x"][..]),
        ("switch", &["--create=fix/x"]),
        ("checkout", &["-qb", "fix/x"]),
        ("worktree", &["add", "-b", "perf/x", "../x", "origin/main"]),
        ("worktree", &["add", "../x"]),
        ("branch", &["fix/x", "main"]),
    ] {
        assert!(starts_work(subcommand, rest), "{subcommand} {rest:?}");
    }
    for (subcommand, rest) in [
        ("switch", &["main"][..]),
        ("checkout", &["--", "a.rs"]),
        ("worktree", &["add", "-q", "--detach", "/tmp/base", "main"]),
        ("worktree", &["list"]),
        ("worktree", &["add", "../review", "origin/main"]),
        ("branch", &["-D", "old"]),
        ("branch", &["--show-current"]),
    ] {
        assert!(!starts_work(subcommand, rest), "{subcommand} {rest:?}");
    }
}

#[test]
fn the_choice_is_read_by_number_in_any_language() {
    let answered = |question: &str, options: [&str; 2], answer: &str| {
        observed_choice(
            &json!([{"question": question, "options": options, "answer": answer}]),
            "https://github.com/acme/shop/issues/371",
        )
    };
    let spanish = ["1. Planificar primero", "2. Implementar directamente"];
    let ask = "¿Planificar primero? [deliver 371]";
    assert_eq!(answered(ask, spanish, spanish[0]), Some(Choice::Plan));
    assert_eq!(answered(ask, spanish, spanish[1]), Some(Choice::Direct));
    let russian = ["1. Сначала план (Рекомендуется)", "2. Сразу делать"];
    assert_eq!(
        answered("Задача #371? [deliver 371]", russian, russian[1]),
        Some(Choice::Direct)
    );
    // The user's own words are an answer the agent reads.
    assert_eq!(answered(ask, spanish, "hazlo ya"), Some(Choice::Other));
    // Craft's English options are read without their numbers.
    let reworded = ["Implement directly (Recommended)", "Plan first"];
    assert_eq!(
        answered("How should I proceed?", reworded, reworded[0]),
        Some(Choice::Direct)
    );
    // Another question is no answer to this one.
    assert_eq!(
        answered("#371: which repository?", ["spring", "guava"], "guava"),
        None
    );
    for (question, options) in [
        ("¿Planificar? [deliver 1371]", spanish),
        ("371: which format?", ["1. JSON", "2. CSV"]),
        (
            "Approve plan issue-371 revision 1? [issue-371@1]",
            ["1. Approve", "2. Change the plan"],
        ),
    ] {
        assert_eq!(answered(question, options, options[1]), None, "{question}");
    }
}

#[test]
fn programs_whose_writes_are_not_named_are_known() {
    for command in [
        "python3 - <<'E'\nopen('a','w')\nE",
        "cd x && git apply p.diff",
        "sh ./w.sh",
    ] {
        assert!(writes_unseen(command), "{command}");
    }
    for command in [
        "rg python",
        "git grep -n apply 'my src'",
        "git -C x log --grep apply",
        "npx rg applyDiscount",
        "bash -lc 'rg x src'",
        "cargo test",
        "git status",
        "cat a.py",
    ] {
        assert!(!writes_unseen(command), "{command}");
    }
}

#[test]
fn the_projects_own_read_is_a_pickup() {
    let args = ["read".to_owned(), "90071".to_owned()];
    let read = |command: &str| configured_reads(command, "team-task-cli", &args, "90071");
    assert_eq!(
        read("cd x && team-task-cli read 371"),
        Some(vec!["371".into()])
    );
    assert_eq!(read("team-task-cli read $i"), Some(Vec::new()));
    for other in [
        "team-task-cli search 371",
        "team-task-cli read",
        "other read 371",
    ] {
        assert_eq!(read(other), None, "{other}");
    }
}
