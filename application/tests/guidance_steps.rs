//! A prompt's hint carries the concrete step of the guidance its request selects: the check
//! that tells two causes apart when a failure is investigated, the verification step when the
//! request turns to verifying. A step the session was shown is not sent again until a
//! compaction; a request that only asks to explain, or that names a skill itself, gets none.
mod support;
use serde_json::{Value, json};
use support::Repo;

const DEBUGGING: &str = "step: Before changing code, name two plausible causes";
const VERIFY: &str = "step: Name the claim and the revision it is checked on";
const REPLACEMENT: &str = "step: Run the baseline revision and the replacement";

fn hook(lifecycle: &str, repo: &Repo, extra: Value) -> String {
    let mut payload = json!({"session_id": "S1", "cwd": repo.path()});
    for (key, value) in extra.as_object().unwrap() {
        payload[key] = value.clone();
    }
    let args: Vec<String> = [
        "claude",
        lifecycle,
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .iter()
    .map(|a| a.to_string())
    .collect();
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert_eq!(wire.exit_code, 0, "{lifecycle}: {}", wire.stderr);
    wire.stdout
}

/// The context the model is shown for a prompt; empty when the hook says nothing.
fn prompt(repo: &Repo, text: &str) -> String {
    let said = hook("before-prompt", repo, json!({"prompt": text}));
    if said.is_empty() {
        return String::new();
    }
    let output: Value = serde_json::from_str(&said).unwrap();
    output["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

fn started(name: &str) -> Repo {
    let repo = Repo::new(
        name,
        &[(
            "src/round.js",
            "export const round = (x) => Math.round(x * 100) / 100;\n",
        )],
    );
    hook("session-start", &repo, json!({"source": "startup"}));
    repo
}

#[test]
fn an_investigation_then_a_verification_each_get_their_step_once() {
    let repo = started("steps-stages");
    let investigate = prompt(&repo, "Investigate why the rounding test fails for 2.675");
    assert!(investigate.contains(DEBUGGING), "{investigate}");
    assert!(
        investigate.contains("systematic-debugging.md)"),
        "the step names its reference: {investigate}"
    );
    assert!(
        !investigate.contains(
            "read: craft-engineering:testing-engineering/references/systematic-debugging.md"
        ),
        "the step's reference is not listed twice: {investigate}"
    );
    // The request changes stage: verification adds its step, the debugging one was shown.
    let verify = prompt(&repo, "Verify the fix for the failing rounding test");
    assert!(verify.contains(VERIFY), "{verify}");
    assert!(!verify.contains(DEBUGGING), "{verify}");
    assert!(!verify.contains("systematic-debugging.md"), "{verify}");
    // Nothing new: neither the step nor its reference is resent, so the hint stays quiet.
    let again = prompt(&repo, "Debug why the rounding test is failing");
    assert_eq!(again, "");
    // A compaction drops what the model held, so the step comes back.
    hook("before-compact", &repo, json!({"trigger": "auto"}));
    hook("after-compact", &repo, json!({"source": "compact"}));
    let after = prompt(&repo, "Debug why the rounding test is failing");
    assert!(after.contains(DEBUGGING), "{after}");
}

#[test]
fn explaining_naming_a_skill_or_chatting_gets_no_step() {
    let repo = started("steps-none");
    let explain = prompt(&repo, "Explain how rounding works in src/round.js");
    assert!(!explain.contains("step:"), "{explain}");
    let named = prompt(
        &repo,
        "Investigate the failing rounding test with /craft-engineering:testing-engineering",
    );
    assert!(!named.contains("step:"), "{named}");
    let chat = prompt(&repo, "thanks, that looks good");
    assert!(!chat.contains("step:"), "{chat}");
}

#[test]
fn a_replaced_implementation_gets_the_comparison_step() {
    let repo = started("steps-replacement");
    let said = prompt(
        &repo,
        "The config parser was replaced in the latest commit. Find out whether people who already use it are affected. Do not change the code.",
    );
    assert!(said.contains(REPLACEMENT), "{said}");
    assert!(said.contains("behavior-comparison.md)"), "{said}");
}

/// An export that installs skills under their namespaced names, as overlay hosts do:
/// `packages/<package>/skills/<package>-<skill>/…`.
fn overlay(repo: &Repo) -> std::path::PathBuf {
    let base = std::path::PathBuf::from(repo.path()).with_extension("overlay");
    let _ = std::fs::remove_dir_all(&base);
    let package = base.join("packages/craft-engineering");
    let write = |relative: &str, text: &str| {
        let file = package.join(relative);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    write("source-capability.json", r#"{"name": "craft-engineering"}"#);
    for reference in [
        "craft-engineering-foundations/references/languages/javascript.md",
        "craft-engineering-testing-engineering/references/systematic-debugging.md",
    ] {
        write(&format!("skills/{reference}"), "# Guidance\n");
    }
    std::fs::canonicalize(base).unwrap()
}

#[test]
fn references_and_steps_name_the_file_the_installed_layout_holds() {
    let repo = started("steps-overlay");
    let base = overlay(&repo);
    // The same file as the layout's: compared as files, since a canonical path on Windows
    // carries a verbatim prefix the route's path does not.
    let installed = |named: &Value, relative: &str| {
        let expected = base
            .join("packages/craft-engineering/skills")
            .join(relative);
        let named = std::path::Path::new(named.as_str().expect("a path"));
        assert!(named.is_file(), "{}", named.display());
        assert_eq!(
            std::fs::canonicalize(named).unwrap(),
            std::fs::canonicalize(expected).unwrap()
        );
    };
    let plan = repo
        .cli(&[
            "route",
            "--prompt",
            "Investigate why the rounding test fails for 2.675",
            "--file",
            "src/round.js",
            "--bundle",
            base.to_str().unwrap(),
        ])
        .unwrap();
    let javascript = "craft-engineering:foundations/references/languages/javascript.md";
    assert!(
        plan["references"]
            .as_array()
            .unwrap()
            .contains(&json!(javascript)),
        "{plan}"
    );
    installed(
        &plan["paths"][javascript],
        "craft-engineering-foundations/references/languages/javascript.md",
    );
    installed(
        &plan["steps"][0]["path"],
        "craft-engineering-testing-engineering/references/systematic-debugging.md",
    );
    // Every path named is a file the layout holds.
    for (reference, _) in plan["paths"].as_object().unwrap() {
        assert!(std::path::Path::new(plan["paths"][reference].as_str().unwrap()).is_file());
    }
}

#[test]
fn ordinary_questions_get_the_step_of_their_workflow_once() {
    for (name, first, again, step) in [
        (
            "steps-story",
            "Can I approve this story: 10 points for orders over $50?",
            "Is this story ready to approve?",
            "While one is open, ask it and give no unconditional verdict",
        ),
        (
            "steps-impact",
            "We want to change the threshold to $75. What does that affect?",
            "Is it safe to remove the old threshold?",
            "keep consumers outside this checkout unknown",
        ),
        (
            "steps-manual",
            "How do I reproduce this bug by hand?",
            "Give me steps to check it manually",
            "A step nobody ran is not-run, never passed",
        ),
        (
            "steps-credibility",
            "Can I trust these tests?",
            "Are these tests reliable?",
            "Name a plausible defect the tests should catch",
        ),
        (
            "steps-rollout",
            "Errors went up after the deploy, should we roll back?",
            "Is the new release healthy?",
            "what a rollback would not undo; the operator decides",
        ),
        (
            "steps-review",
            "Is this PR safe to merge?",
            "Can I merge this PR?",
            "finding nothing does not prove it safe",
        ),
    ] {
        let repo = started(name);
        let said = prompt(&repo, first);
        assert!(said.contains(step), "{first}: {said}");
        let repeated = prompt(&repo, again);
        assert!(!repeated.contains(step), "{again}: {repeated}");
    }
}

#[test]
fn unchanged_standards_are_not_resent_once_their_step_was() {
    let repo = started("steps-standards");
    let project = std::path::Path::new(repo.path()).join(".craft");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(
        project.join("project.json"),
        r#"{"formatVersion": 1, "standards": [{"id": "commits", "anchor": "conventional-commits"}]}"#,
    )
    .unwrap();
    let first = prompt(&repo, "Investigate why the rounding test fails");
    assert!(
        first.contains(DEBUGGING) && first.contains("- commits"),
        "{first}"
    );
    assert_eq!(prompt(&repo, "Debug why the rounding test is failing"), "");
    // A step the session has not seen is still sent.
    let rollout = prompt(
        &repo,
        "Errors went up after the deploy, should we roll back?",
    );
    assert!(rollout.contains("the operator decides"), "{rollout}");
}

/// What the host is told when Craft refuses this call of `repo`'s session.
fn refused(repo: &Repo, tool: &str, input: Value) -> String {
    let payload =
        json!({"session_id": "S1", "cwd": repo.path(), "tool_name": tool, "tool_input": input});
    let args = [
        "claude",
        "before-tool",
        "--package",
        "craft-delivery",
        "--handler",
        "deliver",
    ]
    .map(str::to_owned);
    let (wire, _) = craft_application::hook::run(&args, &mut payload.to_string().as_bytes());
    assert!(
        wire.exit_code == 2 || wire.stdout.contains(r#""permissionDecision":"deny""#),
        "{tool}: {} {}",
        wire.stdout,
        wire.stderr
    );
    format!("{}{}", wire.stdout, wire.stderr)
}

#[test]
fn a_denied_tool_leaves_the_question_its_step_and_the_next_edit_its_guidance() {
    let policy = r#"{"formatVersion": 1, "safety": {"enabled": true, "deny": [
        {"id": "no-tests-here", "command": ["npm", "test"], "reason": "runs in CI only"}]}}"#;
    for (name, question, again, step) in [
        (
            "denied-story",
            "Can I approve this story: 10 points for orders over $50?",
            "Is this story ready to approve?",
            "give no unconditional verdict",
        ),
        (
            "denied-impact",
            "We want to change the threshold to $75. What does that affect?",
            "Is it safe to remove the old threshold?",
            "keep consumers outside this checkout unknown",
        ),
        (
            "denied-manual",
            "How do I reproduce this bug by hand?",
            "Give me steps to check it manually",
            "A step nobody ran is not-run, never passed",
        ),
        (
            "denied-credibility",
            "Can I trust these tests?",
            "Are these tests reliable?",
            "or say it was not run",
        ),
        (
            "denied-rollout",
            "Errors went up after the deploy, should we roll back?",
            "Is the new release healthy?",
            "Name the next read-only check",
        ),
        (
            "denied-review",
            "Is this PR safe to merge?",
            "Can I merge this PR?",
            "which checks ran and which did not",
        ),
    ] {
        let repo = started(name);
        repo.write(".craft/project.json", policy);
        // Refused before any request: the step is still owed.
        let said = refused(&repo, "Bash", json!({"command": "npm test"}));
        assert!(said.contains("runs in CI only"), "{said}");
        let first = prompt(&repo, question);
        assert!(first.contains(step), "{question}: {first}");
        // Refused while answering: the model still holds the step, and the question stays one.
        refused(&repo, "Bash", json!({"command": "npm test"}));
        let repeated = prompt(&repo, again);
        assert!(!repeated.contains(step), "{again}: {repeated}");
        assert!(
            !repeated.contains("intent: implement"),
            "{again}: {repeated}"
        );
        hook("before-compact", &repo, json!({"trigger": "auto"}));
        hook("after-compact", &repo, json!({"source": "compact"}));
        assert!(prompt(&repo, again).contains(step), "{again}");
    }

    // An edit that is refused changes nothing, so the next one is still told what applies.
    let repo = started("denied-edit");
    repo.write(".craft/project.json", policy);
    let outside = json!({"command": "rm -rf ~/projects && sed -i s/a/b/ src/round.js"});
    let said = refused(&repo, "Bash", outside);
    assert!(!said.contains("Routing hints"), "{said}");
    let edit = json!({"tool_name": "Edit", "tool_input": {
        "file_path": format!("{}/src/round.js", repo.path()), "old_string": "100", "new_string": "10"}});
    let hint = hook("before-tool", &repo, edit);
    assert!(hint.contains("javascript.md"), "{hint}");
}
