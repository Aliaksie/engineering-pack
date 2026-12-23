use super::*;
use serde_json::json;

fn named(head: Option<&str>, base: Option<&str>) -> Option<Opened> {
    Some(Opened {
        head: head.map(str::to_owned),
        base: base.map(str::to_owned),
    })
}

#[test]
fn a_command_that_opens_a_pull_request_is_known_with_its_branches() {
    for (command, expected) in [
        ("gh pr create --fill", named(None, None)),
        (
            "cd x && git push -u origin f && gh pr create --base main --head me:fix/x -t T",
            named(Some("fix/x"), Some("main")),
        ),
        (
            "gh pr new -B dev -H=fix/x",
            named(Some("fix/x"), Some("dev")),
        ),
        ("gh pr create --head \"$b\"", named(None, None)),
        (
            "glab mr create -s fix/x -b main",
            named(Some("fix/x"), Some("main")),
        ),
        (
            "az repos pr create --source-branch refs/heads/fix/x",
            named(Some("fix/x"), None),
        ),
        (
            "gh api repos/o/r/pulls -f head=fix/x -f base=main -f title=T",
            named(Some("fix/x"), Some("main")),
        ),
        (
            "glab api -X POST projects/1/merge_requests",
            named(None, None),
        ),
        (
            "git push -o merge_request.create origin f",
            named(None, None),
        ),
        ("gh pr create -Hfix/x", named(Some("fix/x"), None)),
        ("gh api repos/o/r/pulls/ -f title=T", named(None, None)),
        (
            "az rest --method post --uri https://dev.azure.com/o/p/_apis/git/repositories/r/pullrequests?api-version=7.1",
            named(None, None),
        ),
        (
            "az devops invoke --area git --resource pullRequests --http-method POST",
            named(None, None),
        ),
        ("timeout 60 gh pr create --fill", named(None, None)),
        ("if true; then gh pr create --fill; fi", named(None, None)),
    ] {
        assert_eq!(opened(command), expected, "{command}");
    }
    for command in [
        "gh pr view 3",
        "gh pr edit 3 --title x",
        "gh pr merge 3",
        "gh pr create --help",
        "gh pr create -h",
        "az rest --method get --uri https://x/pullrequests",
        "gh pr create --dry-run",
        "gh api repos/o/r/pulls",
        "gh api repos/o/r/pulls/3/comments -f body=x",
        "gh issue create --title 'gh pr create'",
        "echo gh pr create",
        "git push origin f",
        "git commit -m 'then\ngh pr create'",
    ] {
        assert_eq!(opened(command), None, "{command}");
    }
}

#[test]
fn a_tool_that_opens_a_pull_request_is_known_whatever_its_server() {
    let input = json!({"head": "fix/x", "base": "main"});
    for tool in [
        "mcp__github__create_pull_request",
        "GitHub-createPullRequest",
    ] {
        assert_eq!(
            tool_opened(tool, &input),
            named(Some("fix/x"), Some("main"))
        );
    }
    let gitlab = json!({"source_branch": "fix/x"});
    assert_eq!(
        tool_opened("mcp__gitlab__create_merge_request", &gitlab),
        named(Some("fix/x"), None)
    );
    for tool in [
        "create_pull_request_review",
        "get_pull_request",
        "createIssue",
    ] {
        assert_eq!(tool_opened(tool, &input), None, "{tool}");
    }
}

#[test]
fn only_a_numbered_answer_to_this_branchs_question_is_the_users_choice() {
    let spanish = ["1. Revisar primero", "2. Abrir ya"];
    let seen = |question: &str, options: [&str; 2], answer: &str| {
        observed_choice(
            &json!([{"question": question, "answer": answer, "options": options}]),
            "fix/x",
        )
    };
    let ask = "¿Revisar antes del PR? [review fix/x]";
    assert_eq!(seen(ask, spanish, spanish[0]), Some(Choice::Review));
    assert_eq!(seen(ask, spanish, spanish[1]), Some(Choice::Open));
    for (question, options, answer) in [
        (ask, spanish, "2. otra cosa"),
        (ask, ["Review", "Open"], "Open"),
        ("¿Revisar? [review fix/xy]", spanish, spanish[1]),
        ("fix/x: which format?", spanish, spanish[1]),
    ] {
        assert_eq!(
            seen(question, options, answer),
            None,
            "{question} / {answer}"
        );
    }
}
