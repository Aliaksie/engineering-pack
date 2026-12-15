use super::*;

fn settings(services: Value) -> Value {
    json!({ "services": services })
}

fn only(settings: &Value) -> Value {
    let checks = plan(settings);
    assert_eq!(checks.len(), 1, "{checks:?}");
    checks[0].clone()
}

fn ran(exit: i64, output: &str) -> Value {
    json!({"started": true, "exit": exit, "timedOut": false, "output": output})
}

fn code(check: &Value, ran: &Value) -> String {
    let result = outcome(check, ran);
    assert!(
        CODES.contains(&result["code"].as_str().unwrap()),
        "{result}"
    );
    result["code"].as_str().unwrap().to_string()
}

fn github() -> Value {
    only(&settings(
        json!({"codehost": {"setup": "github", "repository": "org/repo"}}),
    ))
}

fn gitlab() -> Value {
    only(&settings(
        json!({"codehost": {"setup": "gitlab", "repository": "group/sub/repo", "host": "gitlab.example.com"}}),
    ))
}

fn jira() -> Value {
    only(&settings(
        json!({"tasks": {"setup": "jira", "site": "team.atlassian.net"}}),
    ))
}

#[test]
fn each_setup_reads_its_target_without_parameters() {
    let both = plan(&settings(json!({
        "codehost": {"setup": "github", "repository": "org/repo"},
        "tasks": {"setup": "github-project", "repository": "org/repo",
                  "project": {"owner": "org", "number": 3}},
    })));
    assert_eq!(both[0]["command"], "gh");
    assert_eq!(
        both[0]["args"],
        json!(["repo", "view", "org/repo", "--json", "name"])
    );
    assert_eq!(both[1]["service"], "tasks");
    assert_eq!(
        both[1]["args"],
        json!(["project", "view", "3", "--owner", "org", "--format", "json"])
    );
    assert_eq!(both[1]["target"], "Project org/3");
    assert_eq!(gitlab()["command"], "glab");
    assert_eq!(
        gitlab()["args"],
        json!([
            "repo",
            "view",
            "https://gitlab.example.com/group/sub/repo",
            "--output",
            "json"
        ])
    );
    assert_eq!(jira()["command"], "acli");
    assert_eq!(jira()["args"][0], "jira");
    assert_eq!(jira()["timeoutSeconds"], TIMEOUT_SECONDS);
}

#[test]
fn a_binding_command_wins_and_git_is_not_checked() {
    let check = only(&settings(json!({
        "git": {"provider": "git", "transport": "cli", "command": "git"},
        "codehost": {"setup": "github", "repository": "org/repo", "command": "/opt/gh/bin/gh"},
    })));
    assert_eq!(check["command"], "/opt/gh/bin/gh");
    // A command path of its own still names the GitHub CLI in the fix.
    let result = outcome(
        &check,
        &json!({"started": false, "error": "cannot start /opt/gh/bin/gh: No such file or directory (os error 2)"}),
    );
    assert_eq!(result["code"], "command-missing");
    assert!(result["fix"].as_str().unwrap().contains("GitHub CLI"));
}

#[test]
fn mcp_and_unknown_reads_plan_no_command() {
    for services in [
        json!({"tasks": {"setup": "jira", "transport": "mcp", "site": "team.atlassian.net"}}),
        json!({"codehost": {"setup": "github", "transport": "mcp", "repository": "org/repo"}}),
        json!({"tasks": {"provider": "linear", "transport": "cli", "command": "linear",
                         "operations": {"task.read": {"args": ["issue", "{id}"]}}}}),
    ] {
        let check = only(&settings(services));
        assert_eq!(check["code"], "not-checked", "{check}");
        assert!(check.get("command").is_none() && check.get("args").is_none());
        assert!(check["reason"].as_str().is_some_and(|r| !r.is_empty()));
    }
    assert!(plan(&json!({})).is_empty());
}

#[test]
fn outcomes_are_stable_for_each_cli() {
    let cases = [
        // gh, as it prints them.
        (github(), ran(0, "{\"name\":\"repo\"}"), "ok"),
        (
            github(),
            ran(
                4,
                "To get started with GitHub CLI, please run:  gh auth login\nAlternatively, populate the GH_TOKEN environment variable",
            ),
            "not-logged-in",
        ),
        (
            github(),
            ran(
                1,
                "HTTP 401: Bad credentials (https://api.github.com/graphql)\nTry authenticating with:  gh auth login -h github.com",
            ),
            "not-logged-in",
        ),
        (
            github(),
            ran(
                1,
                "HTTP 403: Resource not accessible by integration (https://api.github.com/graphql)",
            ),
            "access-denied",
        ),
        (
            github(),
            ran(
                1,
                "GraphQL: Could not resolve to a Repository with the name 'org/repo'. (repository)",
            ),
            "not-found",
        ),
        (github(), ran(1, "something unexpected happened"), "failed"),
        // glab.
        (gitlab(), ran(0, "{}"), "ok"),
        (
            gitlab(),
            ran(
                1,
                "none of the git remotes configured for this repository points to a known GitLab host. Please use `glab auth login` to authenticate",
            ),
            "not-logged-in",
        ),
        (gitlab(), ran(1, "ERROR: 401 Unauthorized"), "not-logged-in"),
        (gitlab(), ran(1, "ERROR: 403 Forbidden"), "access-denied"),
        (
            gitlab(),
            ran(1, "ERROR: 404 Project Not Found"),
            "not-found",
        ),
        (gitlab(), ran(2, "unknown flag: --output"), "failed"),
        // acli.
        (jira(), ran(0, "[]"), "ok"),
        (
            jira(),
            ran(
                1,
                "✗ Error: unauthorized: use 'acli jira auth login' to authenticate",
            ),
            "not-logged-in",
        ),
        (
            jira(),
            ran(1, "Error: you do not have permission to browse projects"),
            "access-denied",
        ),
        (jira(), ran(1, "Error: site does not exist"), "not-found"),
        (jira(), ran(3, "panic"), "failed"),
    ];
    for (check, ran, expected) in cases {
        assert_eq!(code(&check, &ran), expected, "{check} {ran}");
    }
    for check in [github(), gitlab(), jira()] {
        let missing = json!({"started": false, "error": format!("cannot start {}: No such file or directory (os error 2)", check["command"].as_str().unwrap())});
        assert_eq!(code(&check, &missing), "command-missing");
        let late = json!({"started": true, "exit": null, "timedOut": true, "output": ""});
        assert_eq!(code(&check, &late), "timeout");
        let other =
            json!({"started": false, "error": "cannot start: Permission denied (os error 13)"});
        assert_eq!(code(&check, &other), "failed");
    }
}

#[test]
fn fixes_name_the_cli_host_and_project_scope() {
    let login = outcome(&gitlab(), &ran(1, "401 Unauthorized"));
    assert_eq!(
        login["fix"],
        "Run `glab auth login --hostname gitlab.example.com`, or set GITLAB_TOKEN for this shell"
    );
    let project = only(&settings(
        json!({"tasks": {"setup": "github-project", "repository": "org/repo",
        "project": {"owner": "org", "number": 3}}}),
    ));
    let denied = outcome(
        &project,
        &ran(
            1,
            "error: your authentication token is missing required scopes [read:project]",
        ),
    );
    assert_eq!(denied["code"], "access-denied");
    assert!(
        denied["fix"]
            .as_str()
            .unwrap()
            .contains("gh auth refresh -s read:project")
    );
    let ok = outcome(&github(), &ran(0, "{}"));
    assert_eq!(ok["status"], "ok");
    assert!(ok.get("fix").is_none() && ok.get("said").is_none());
}

#[test]
fn what_the_command_said_is_redacted() {
    let result = outcome(
        &github(),
        &ran(
            1,
            "\n  failed for ghp_abcdefghijklmnopqrstuvwxyz0123456789 at https://user:s3cret@example.com/x with key a1B2c3D4e5F6g7H8i9J0k1L2m3\nsecond line",
        ),
    );
    let said = result["said"].as_str().unwrap();
    assert_eq!(
        said,
        "failed for [redacted] at https://[redacted]@example.com/x with key [redacted]"
    );
    for text in [
        said,
        result["fix"].as_str().unwrap(),
        result["detail"].as_str().unwrap(),
    ] {
        assert!(!text.contains("s3cret") && !text.contains("ghp_"), "{text}");
    }
    let long = "x".repeat(300);
    assert_eq!(redacted_line(&long).unwrap().chars().count(), 201);
    assert_eq!(
        redacted_line("api.github.com/graphql"),
        Some("api.github.com/graphql".into())
    );
}
