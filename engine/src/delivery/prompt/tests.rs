use super::{request, states_decision};

fn intent(prompt: &str) -> Option<&'static str> {
    request(prompt).map(|request| request.intent)
}

fn artifact(prompt: &str) -> Option<&'static str> {
    request(prompt).and_then(|request| request.artifact)
}

#[test]
fn questions_that_need_no_project_work_get_no_hint() {
    for prompt in [
        "Which HTTP status code means \"Too Many Requests\"?\n\nWrite only the number to `ANSWER.md` at the repository root. Do not change any other file.",
        "What status code does the API return for a missing order?",
        "Write only the number to `ANSWER.md` at the repository root.",
    ] {
        assert_eq!(intent(prompt), None, "{prompt}");
    }
    assert_eq!(
        intent("What is the status of the invoice export?"),
        Some("status")
    );
}

#[test]
fn where_the_result_goes_never_decides_the_request() {
    for (prompt, expected) in [
        (
            "Find every place we read SMTP_HOST and save the list to notes/smtp.md",
            Some("locate"),
        ),
        (
            "Which services call the billing API? Put the answer in docs/callers.md.",
            Some("locate"),
        ),
        (
            "Plan the migration and write the plan to PLAN.md.",
            Some("plan"),
        ),
        (
            "The 3.0 notes must list every mention of `LEGACY_TAX_RATE`. Write them to `ANSWER.md`.",
            None,
        ),
        ("Write them to ANSWER.md", None),
        // Writing a file is the request when what is written is new work.
        (
            "Write a regression test for the rounding bug",
            Some("verify"),
        ),
        (
            "Update ANSWER.md with the corrected totals",
            Some("implement"),
        ),
        (
            "Implement the discount cap described in PLAN.md",
            Some("implement"),
        ),
    ] {
        assert_eq!(intent(prompt), expected, "{prompt}");
    }
}

#[test]
fn someone_elses_plans_are_context_and_their_question_is_the_request() {
    assert_eq!(
        intent(
            "A teammate wants to change the signature of `DiscountPolicy.applyDiscount` and asked which methods call it directly. Write the answer to `ANSWER.md`."
        ),
        Some("locate")
    );
    // The task text as written: hard-wrapped mid-sentence.
    assert_eq!(
        intent(
            "A teammate wants to change the signature of `DiscountPolicy.applyDiscount` in this\nrepository and asked which methods call it directly.\n\nWrite the answer to `ANSWER.md` at the repository root, one caller per line, as\n`<path from the repository root>#<method name>`, for example\n`src/main/java/com/acme/billing/Example.java#run`. Do not change any other file.\n"
        ),
        Some("locate")
    );
    assert_eq!(intent("The team wants to migrate the orders table"), None);
    assert_eq!(
        intent("My colleague is going to rename Order. Where is it used?"),
        Some("locate")
    );
}

#[test]
fn pasted_material_after_a_question_does_not_decide() {
    assert_eq!(
        intent("so we paln this ?\n\nFix routing contamination from output artifacts."),
        None
    );
    assert_eq!(
        intent("can we plan this?\n\nAdd a retry to the webhook sender."),
        Some("plan")
    );
    assert_eq!(
        intent("Fix the retry.\n\nThe sender drops webhooks?"),
        Some("implement")
    );
}

#[test]
fn text_the_host_relays_is_not_the_users_request() {
    for prompt in [
        "<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n<summary>Background command \"cargo test\" completed</summary>\n<result>Review the PRD, then fix the rounding bug.</result>\n</task-notification>",
        "Another Claude session sent a message:\n<agent-message from=\"a83f08e999a615e4d\">\n[Subagent hand-back] The text below is the final report of a subagent.\n\nWrite user stories for each persona. Review the acceptance criteria.\n</agent-message>",
        "<system-reminder>Write tests for the refund flow.</system-reminder>",
        "<agent-message from=\"a1\">\nFix the parser",
    ] {
        assert_eq!(intent(prompt), None, "{prompt}");
    }
    // The user's own words around relayed text still decide.
    assert_eq!(
        intent("<system-reminder>Write tests for x.</system-reminder>\nFix the rounding bug"),
        Some("implement")
    );
    assert_eq!(
        intent("Plan the migration\n<agent-message from=\"a1\">\nFix the parser\n</agent-message>"),
        Some("plan")
    );
    // A closing tag the host writes with attributes ends its block.
    assert_eq!(
        intent(
            "<system-reminder>\nWrite tests for x.\n</system-reminder id=\"r1\">\nFix the rounding bug"
        ),
        Some("implement")
    );
    assert_eq!(
        intent(
            "<system-reminder>Write tests for x.</system-reminder id=\"r1\"> Fix the rounding bug"
        ),
        Some("implement")
    );
    // A longer tag name that shares the prefix does not close it.
    assert_eq!(
        intent("<system-reminder>\nFix the parser\n</system-reminders>\nstill relayed"),
        None
    );
    // A tag the host does not relay is the user's text.
    assert_eq!(
        intent("<notes>\nFix the rounding bug\n</notes>"),
        Some("implement")
    );
}

#[test]
fn a_prohibition_bounds_a_request_and_is_never_one() {
    assert_eq!(
        intent(
            "Your claude.ai usage limit has reset. Continue the task you were working on when the limit was reached; do not repeat work that is already complete."
        ),
        None
    );
    assert_eq!(
        intent("Don't fix it yet, explain why it fails"),
        Some("investigate")
    );
    assert_eq!(
        intent("Never mind, fix the rounding bug"),
        Some("implement")
    );
    assert_eq!(
        intent("Fix the parser and do not touch the tests"),
        Some("implement")
    );
    assert_eq!(
        intent("Does checkout already send an email?"),
        Some("investigate")
    );
}

#[test]
fn a_line_break_inside_a_sentence_does_not_end_it() {
    assert_eq!(
        intent("Where is the discount\ncalculated for promo codes?"),
        Some("locate")
    );
    assert_eq!(
        intent("Plan the discount cap for each\nstorefront, but do not implement it yet."),
        Some("plan")
    );
    // A new line that starts a sentence or a list item still ends the clause.
    assert_eq!(
        intent("The team wants a cap\nFix the rounding bug"),
        Some("implement")
    );
    assert_eq!(
        intent("Notes from the call\n- fix the rounding bug"),
        Some("implement")
    );
}

#[test]
fn dotted_names_stay_one_word() {
    assert_eq!(
        intent("Explain `Order.total` in src/order.js"),
        Some("investigate")
    );
    assert_eq!(intent("Where is v2.3 configured?"), Some("locate"));
}

#[test]
fn assessing_a_spec_and_recording_an_adr_name_their_artifact() {
    for prompt in [
        "Review the PRD for bulk cancellation",
        "What is missing from this spec?",
        "Can you check the requirements for contradictions?",
        "Is the requirement clear enough?",
    ] {
        assert_eq!(artifact(prompt), Some("spec-audit"), "{prompt}");
    }
    for prompt in [
        "Write user stories for bulk cancellation",
        "Split the epic into smaller stories",
        "Review the ADR for the queue",
        "Plan the migration",
    ] {
        assert_eq!(artifact(prompt), None, "{prompt}");
    }
    assert_eq!(artifact("Write an ADR for event sourcing"), Some("adr"));
    assert_eq!(
        artifact("Should we split orders out? Write an ADR"),
        Some("adr")
    );
}

#[test]
fn openers_do_not_change_the_request() {
    for prompt in [
        "Please review PR 42",
        "can you review this?",
        "I'd like you to review it",
    ] {
        assert_eq!(intent(prompt), Some("review"), "{prompt}");
    }
    assert_eq!(intent("Go ahead and fix it"), Some("implement"));
    assert_eq!(intent("yes, go ahead"), None);
}

#[test]
fn statements_and_conversation_questions_name_no_intent() {
    for prompt in [
        "Review comments are addressed, push the fix",
        "Fix is merged",
        "Where were we?",
        "where did we leave off",
        "thanks!",
    ] {
        assert_eq!(intent(prompt), None, "{prompt}");
    }
    assert_eq!(
        intent("Where do we configure the pool size?"),
        Some("locate")
    );
}

#[test]
fn a_later_change_request_turns_a_lookup_into_implementation() {
    assert_eq!(intent("Find the bug and fix it"), Some("implement"));
    assert_eq!(intent("Why is it slow? Fix it"), Some("implement"));
    assert_eq!(
        intent("Review the change and fix any issues"),
        Some("review")
    );
    assert_eq!(intent("Plan it, then implement it"), Some("plan"));
}

#[test]
fn a_result_phrased_as_a_clause_is_delivered_not_requested() {
    for prompt in [
        "Write what you find to `compat-report.json`.",
        "Save what you found to notes/findings.md",
        "Put whatever you learn in REPORT.md",
        "Write your answer to ANSWER.md",
        "Record how it went in run-log.md",
        "Find out whether the export still works. Write what you find to REPORT.md.",
    ] {
        assert_ne!(intent(prompt), Some("implement"), "{prompt}");
    }
    assert_eq!(
        intent("Find out why the export is slow and write what you find to REPORT.md"),
        Some("investigate")
    );
    // New work stays new work, even when its object starts like a result.
    assert_eq!(
        intent("Write what the parser should accept into src/grammar.js"),
        Some("implement")
    );
}

#[test]
fn a_request_that_forbids_a_change_is_never_turned_into_one() {
    for (prompt, expected) in [
        (
            "Find out whether callers are affected. Do not change the code. Fix nothing, but write a summary.",
            Some("investigate"),
        ),
        (
            "Check whether the importer handles empty rows. Don't edit any file. Make a list of the gaps.",
            Some("verify"),
        ),
        (
            "Find every caller of the parser, read-only, then build a table of them",
            Some("locate"),
        ),
        (
            "Investigate the timeout without changing the code and fix what you can",
            Some("investigate"),
        ),
    ] {
        assert_eq!(intent(prompt), expected, "{prompt}");
    }
    // A prohibition narrowed to one artifact or scope still allows the change.
    for prompt in [
        "Find the bug and fix it. Do not change any other file.",
        "Find the rounding bug, fix it and do not touch the tests",
        "Find the bug and fix it, but don't change anything else",
    ] {
        assert_eq!(intent(prompt), Some("implement"), "{prompt}");
    }
}

#[test]
fn the_replacement_compatibility_task_is_not_a_code_change() {
    let instruction = include_str!("../../../../evals/tasks/replacement-exit-code/instruction.md");
    assert!(
        matches!(intent(instruction), Some("investigate" | "verify")),
        "{:?}",
        intent(instruction)
    );
}

#[test]
fn a_change_with_a_written_result_is_still_a_change() {
    for prompt in [
        "Fix it and write a summary to NOTES.md",
        "Find the bug, fix it and write what you changed to NOTES.md",
        "Investigate the crash, fix it, then save the findings to REPORT.md",
    ] {
        assert_eq!(intent(prompt), Some("implement"), "{prompt}");
    }
}

#[test]
fn a_requested_change_with_a_test_is_implementation_in_either_order() {
    for prompt in [
        "Fix the rounding bug and write a regression test",
        "Write a failing test for the rounding bug, then fix it",
        "tooling/native-install.mjs: when --current-target is given on an unsupported platform, the error says only \"unsupported current native platform\". Include the detected platform and architecture in the message, and add a test for it. Keep the change minimal.",
        "Include the order id in the refund log line and add a test",
        "Handle an empty cart in the discount calculation and cover it with tests",
    ] {
        assert_eq!(intent(prompt), Some("implement"), "{prompt}");
    }
    // Test work alone keeps its testing-only route.
    assert_eq!(intent("Add a test for the refund rounding"), Some("verify"));
    assert_eq!(
        intent("Write tests for the refund flow, don't change product code"),
        Some("verify")
    );
}

#[test]
fn a_stated_change_then_tests_is_implementation() {
    for prompt in [
        "Compute it in src/domain/invoice.js. Add tests for the new behavior and run them.",
        "Invoices must now carry tax. What `checkout(lines, region)` returns gains `taxCents`, the\nsubtotal times the region's tax rate rounded to the nearest cent, and `totalCents` becomes the\nsubtotal plus that tax. Tax is part of the invoice, so compute it where the invoice is\ncomputed, in `src/domain/invoice.js`; the rates for each region are in `src/adapters/rates.js`.\nAn unknown region is still an error. Add tests for the new behavior and run them.",
        "`totalCents` becomes the subtotal plus tax. Add tests for it and run them.",
        "The checkout result gains `taxCents`. Write tests for the new field.",
        "The invoice must compute tax per region. Add tests for the new behavior.",
        "The parser should also reject empty keys. Add a test and run the suite.",
    ] {
        assert_eq!(intent(prompt), Some("implement"), "{prompt}");
    }
    // Tests for behavior the request does not change keep their testing-only route.
    for prompt in [
        "Add tests for the existing parser and run them.",
        "Write tests for the refund flow",
        "The parser handles empty keys. Add a test for it.",
        "`totalCents` becomes the subtotal plus tax. Add tests for it, don't change product code.",
        "A teammate says the total becomes negative after a refund. Add a test for it.",
        "The total becomes NaN and throws a TypeError. Add a test for it.",
        "Add tests for the invoice. The total must include tax.",
        "Verify the parser. The parser must return an error for empty keys. Add tests and run them.",
        "The test should now pass. Add a test for the flaky case.",
        "Check whether the parser should reject empty keys. Add tests and run them.",
        "Calculate how many tests fail in src/a.js. Add tests and run them.",
        "The export becomes slow in src/x.js. Add tests to measure it.",
    ] {
        assert_eq!(intent(prompt), Some("verify"), "{prompt}");
    }
    // Computing something asked for is no code change.
    for prompt in [
        "Compute the average latency from the logs and report it.",
        "Calculate how many tests fail on main.",
        "Calculate the checksum of this file.",
    ] {
        assert_ne!(intent(prompt), Some("implement"), "{prompt}");
    }
}

#[test]
fn a_test_run_is_talked_about_not_tested() {
    for prompt in [
        "okey add it all in plan ... what with test run ?",
        "what with the test run?",
        "what about the test results from CI?",
        "are the test logs uploaded?",
    ] {
        assert_ne!(intent(prompt), Some("verify"), "{prompt}");
    }
    assert_eq!(intent("what tests cover the refund flow?"), Some("verify"));
    assert_eq!(intent("Add a test for the refund rounding"), Some("verify"));
    assert_eq!(intent("Run the tests"), Some("run-check"));
    assert_eq!(
        intent("check whether the test run passes after the fix"),
        Some("verify")
    );
}

#[test]
fn the_object_decides_what_writing_or_running_asks_for() {
    assert_eq!(intent("Write tests for the refund flow"), Some("verify"));
    assert_eq!(intent("Write an ADR"), Some("plan"));
    assert_eq!(intent("Write a parser for the config"), Some("implement"));
    assert_eq!(intent("Run the order module checks"), Some("run-check"));
    assert_eq!(intent("Run the app"), None);
}

#[test]
fn what_a_request_is_about_decides_the_intent_across_actors() {
    assert_eq!(
        intent("Review the change in services/orders"),
        Some("review")
    );
    assert_eq!(
        intent("Review the PRD for bulk cancellation"),
        Some("story")
    );
    assert_eq!(intent("Review the ADR for the queue"), Some("plan"));
    assert_eq!(
        intent("Draft acceptance criteria for refunds"),
        Some("story")
    );
    assert_eq!(
        intent("Prepare an exploratory test charter"),
        Some("explore")
    );
    assert_eq!(intent("Write a bug report for the coupon field"), None);
    assert_eq!(
        intent("Is the cancellation flow covered by tests?"),
        Some("verify")
    );
    assert_eq!(intent("What are the trade-offs here?"), Some("plan"));
    assert_eq!(intent("Which team owns pricing?"), Some("locate"));
}

#[test]
fn changing_verbs_follow_what_they_change() {
    assert_eq!(intent("Create stories for loyalty points"), Some("story"));
    assert_eq!(intent("Split the epic into smaller stories"), Some("story"));
    assert_eq!(
        intent("Create a REST endpoint for refunds"),
        Some("implement")
    );
    assert_eq!(intent("Add a quantity limit to Order"), Some("implement"));
    assert_eq!(intent("update the plan with the new findings"), None);
    assert_eq!(intent("Write a commit message for these changes"), None);
}

#[test]
fn reading_and_feedback_requests_about_a_change_are_reviews() {
    for prompt in [
        "What do you think of these changes?",
        "Any feedback on my changes?",
        "Look at the diff and point out naming problems",
        "Go through the diff and flag anything risky",
        "Check whether the migration in PR 88 is backwards compatible",
        "Are the tests in this PR enough?",
    ] {
        assert_eq!(intent(prompt), Some("review"), "{prompt}");
    }
    assert_eq!(
        intent("Fix the feedback form validation"),
        Some("implement")
    );
    assert_eq!(intent("Look at the weather"), None);
    assert_eq!(
        intent("Check whether the password change works"),
        Some("verify")
    );
}

#[test]
fn questions_name_impact_effort_progress_and_behavior() {
    assert_eq!(
        intent("What breaks if we change the ID format?"),
        Some("investigate")
    );
    assert_eq!(
        intent("Who is affected if we drop it?"),
        Some("investigate")
    );
    assert_eq!(
        intent("What would it take to split billing out?"),
        Some("plan")
    );
    assert_eq!(intent("How far along is the refund work?"), Some("status"));
    assert_eq!(
        intent("What does the ReconcileJob do?"),
        Some("investigate")
    );
    assert_eq!(
        intent("How do orders and inventory talk?"),
        Some("investigate")
    );
    assert_eq!(intent("How do I run it?"), None);
    assert_eq!(
        intent("Does checkout already send an email?"),
        Some("investigate")
    );
    assert_eq!(intent("Which modules depend on pricing?"), Some("locate"));
    assert_eq!(intent("Is the requirement clear enough?"), Some("story"));
}

#[test]
fn a_named_failure_asks_for_diagnosis() {
    assert_eq!(
        intent("I get NullPointerException at Checkout.java:42"),
        Some("investigate")
    );
    assert_eq!(intent("The error message is confusing"), None);
}

#[test]
fn a_reported_failing_check_asks_for_diagnosis() {
    for prompt in [
        "The test is failing again",
        "Test fails on CI",
        "The checkout e2e tests keep failing",
        "CI is red on main",
        "the nightly build is broken again",
        "Our integration suite crashed overnight",
    ] {
        assert_eq!(intent(prompt), Some("investigate"), "{prompt}");
    }
    // A request, question or condition about a failing check keeps its own reading, and
    // an observation that names no check names no intent.
    for (prompt, expected) in [
        ("Write a failing test for the rounding bug", Some("verify")),
        ("The tests are failing, fix them", Some("implement")),
        ("Run the suite and tell me what fails", Some("run-check")),
        ("How do I make the test fail?", None),
        ("When the build fails, who gets notified?", None),
        ("The save button stays disabled after editing", None),
        ("Fix is merged", None),
    ] {
        assert_eq!(intent(prompt), expected, "{prompt}");
    }
}

#[test]
fn progress_on_ongoing_work_is_a_status_question() {
    for prompt in [
        "Where are we with the invoice export?",
        "where are we on the refund migration",
        "Where do we stand on bulk cancellation?",
        "How is the invoice export going?",
        "How's the payments migration coming along?",
    ] {
        assert_eq!(intent(prompt), Some("status"), "{prompt}");
    }
    assert_eq!(intent("Where are we?"), None);
    assert_eq!(intent("How is it going?"), None);
    assert_eq!(
        intent("Where is the invoice export implemented?"),
        Some("locate")
    );
    assert_eq!(
        intent("How is the session token validated?"),
        Some("investigate")
    );
    assert_eq!(intent("How are you?"), None);
    assert_eq!(
        intent("don't change anything yet, just tell me where the tax is applied"),
        Some("locate")
    );
}

#[test]
fn words_end_at_ascii_punctuation_but_not_at_other_letters() {
    assert_eq!(intent("/review"), Some("review"));
    assert_eq!(intent("review-x"), Some("review"));
    assert_eq!(intent("reviewé"), Some("review"));
    assert_eq!(intent("λ review"), None);
    assert_eq!(intent("review_x"), None);
    assert_eq!(intent("planning"), None);
}

#[test]
fn other_wordings_of_a_known_request_name_the_same_intent() {
    for (prompt, expected) in [
        (
            "Execute the regression suite for payments",
            Some("run-check"),
        ),
        ("Execute the plan we agreed on", None),
        ("Does our test suite cover expired coupons?", Some("verify")),
        ("Do the tests pass on your machine?", None),
        (
            "Give me a charter for testing the new search filters",
            Some("explore"),
        ),
        ("Give me test scenarios for the refund flow", Some("verify")),
        ("Give me the list of changed files", None),
        ("Give me a summary of the session", None),
        ("What depends on the legacy customer API?", Some("locate")),
        ("What calls applyDiscount?", Some("locate")),
        ("What should I use for logging?", None),
        ("Document the decision to use Kafka in an ADR", Some("plan")),
        ("Document the retry helper", Some("implement")),
    ] {
        assert_eq!(intent(prompt), expected, "{prompt}");
    }
    assert_eq!(
        artifact("Document the decision to use Kafka in an ADR"),
        Some("adr")
    );
}

#[test]
fn risks_come_from_the_words_a_request_uses_for_the_work() {
    use super::risks;
    for (prompt, intent, expected) in [
        (
            "Investigate why the rounding test fails",
            "investigate",
            &["debugging"][..],
        ),
        (
            "Why does checkout throw a NullPointerException?",
            "investigate",
            &["debugging"],
        ),
        (
            "Explain how rounding works in src/round.js",
            "investigate",
            &[],
        ),
        (
            "Check whether the flaky upload test is fixed",
            "verify",
            &["flaky-test"],
        ),
        (
            "The parser was replaced. Find out whether existing callers are affected.",
            "investigate",
            &["replacement"],
        ),
        (
            "Is the new client still compatible with v1?",
            "investigate",
            &["compatibility"],
        ),
        (
            "Verify the fix for the regression in totals",
            "verify",
            &["regression"],
        ),
        // A review keeps its own workflow for a failure it reads about.
        ("Review the change that fixes the crash", "review", &[]),
        ("Review the rewritten parser", "review", &["replacement"]),
    ] {
        assert_eq!(risks(prompt, intent), expected, "{prompt}");
    }
    // A pasted template or log is material, not the request.
    let template = "The parser was replaced. Find out whether callers are affected.\n\n```json\n{\"classification\": \"regression | accepted\", \"error\": \"TypeError\"}\n```\nWrite it to report.json.";
    assert_eq!(risks(template, "investigate"), &["replacement"]);
    // Relayed text is not the user's request.
    let relayed = "Explain the cache\n<task-notification>\nbuild failed\n</task-notification>";
    assert_eq!(risks(relayed, "investigate"), &[] as &[&str]);
}

#[test]
fn a_request_that_names_a_skill_chooses_its_guidance() {
    use super::names_skill;
    let skills = [
        "craft-engineering:testing-engineering".to_string(),
        "project:team-review".to_string(),
    ];
    for prompt in [
        "Investigate the failure with /craft-engineering:testing-engineering",
        "use craft-engineering:testing-engineering for this",
        "$craft-engineering-testing-engineering why does it fail?",
        "/testing-engineering: why does the build fail",
        "Apply the testing-engineering skill to the failing test",
        "Run /team-review on it",
    ] {
        assert!(names_skill(prompt, &skills), "{prompt}");
    }
    for prompt in [
        "Investigate why the testing engineering docs are wrong",
        "Review team-review.md",
        "project:team-review",
        "Fix the failing test",
    ] {
        assert!(!names_skill(prompt, &skills), "{prompt}");
    }
}

#[test]
fn a_decision_the_user_states_is_read_from_their_own_words() {
    for stated in [
        "Let's go with option 2.",
        "ok, we decided to round half to even",
        "Decision: keep the exported name",
        "We'll use the ledger rounding; fix the value",
        "Use integers instead of floats for cents",
        "fix the total. I chose the banker's rounding",
        "stick with the old API",
    ] {
        assert!(states_decision(stated), "{stated}");
    }
    for not_stated in [
        "Should we go with option 2?",
        "What did we decide about rounding?",
        "fix the decision table parser",
        "Decision record template please",
        "explain how the value is computed",
        "Use the logs to find the failure",
        "Fill in this template:\n```\ndecision: <text>\n```",
        "The subagent reported:\n> We decided to drop the cache",
        "<agent-message>\n  We decided to drop the cache\n</agent-message>\nsummarize it",
    ] {
        assert!(!states_decision(not_stated), "{not_stated}");
    }
}

/// An ordinary request, the intent it reads as and the risks that select its guidance.
type Asked = (&'static str, Option<&'static str>, &'static [&'static str]);

fn read(cases: &[Asked]) {
    for (prompt, expected, named) in cases {
        assert_eq!(intent(prompt), *expected, "{prompt}");
        if let Some(expected) = expected {
            assert_eq!(super::risks(prompt, expected), *named, "{prompt}");
        }
    }
}

#[test]
fn ordinary_questions_reach_the_workflow_that_answers_them() {
    const IMPACT: &[&str] = &["change-impact"];
    const CREDIBLE: &[&str] = &["test-credibility"];
    read(&[
        (
            "Can I approve this story: 10 points for orders over $50?",
            Some("story"),
            &[],
        ),
        ("Would you sign off on this story?", Some("story"), &[]),
        (
            "Does this story have enough detail for the team?",
            Some("story"),
            &[],
        ),
        (
            "We want to change the threshold to $75. What does that affect?",
            Some("investigate"),
            IMPACT,
        ),
        (
            "I want to raise the limit to $75. What does it impact?",
            Some("investigate"),
            IMPACT,
        ),
        (
            "Where is the shipping rule defined and what happens if we change it?",
            Some("investigate"),
            IMPACT,
        ),
        (
            "What are the current business rules for loyalty points?",
            Some("investigate"),
            &[],
        ),
        (
            "If we rename this field in the order API, who breaks?",
            Some("investigate"),
            IMPACT,
        ),
        (
            "Is it safe to remove the legacy endpoint?",
            Some("investigate"),
            IMPACT,
        ),
        (
            "Will removing this column break any reports?",
            Some("investigate"),
            IMPACT,
        ),
        (
            "Can we safely drop support for v1 clients?",
            Some("investigate"),
            IMPACT,
        ),
        (
            "This used to work before the update",
            Some("investigate"),
            &["regression"],
        ),
        (
            "Search doesn't work anymore",
            Some("investigate"),
            &["regression"],
        ),
        (
            "Export no longer works, please fix it",
            Some("implement"),
            &["regression"],
        ),
        ("How do I reproduce this bug by hand?", Some("explore"), &[]),
        (
            "Give me steps to check the points feature manually",
            Some("explore"),
            &[],
        ),
        (
            "How would I test this without running the code?",
            Some("explore"),
            &[],
        ),
        ("Can I trust these tests?", Some("verify"), CREDIBLE),
        (
            "Do our tests catch it if the threshold is wrong?",
            Some("verify"),
            CREDIBLE,
        ),
        (
            "The tests pass but are they any good?",
            Some("verify"),
            CREDIBLE,
        ),
        (
            "Errors went up after the deploy, should we roll back?",
            Some("investigate"),
            &["rollback"],
        ),
        (
            "Health checks fail since this morning's release",
            Some("investigate"),
            &["rollout"],
        ),
        (
            "Is the new version healthy?",
            Some("investigate"),
            &["rollout"],
        ),
        ("Is this PR safe to merge?", Some("review"), &[]),
        ("Can I merge this PR?", Some("review"), &[]),
        ("Anything wrong with my changes?", Some("review"), &[]),
        (
            "The specification changed in the last commit. Which rules changed, and what does that mean for a customer?",
            Some("investigate"),
            IMPACT,
        ),
        (
            "What changed in the refund rules?",
            Some("investigate"),
            IMPACT,
        ),
        ("Can these two changes ship together?", Some("review"), &[]),
        (
            "Each team says its checks are green. Can they ship together as they are now?",
            Some("review"),
            &[],
        ),
        ("Can we release both together?", Some("review"), &[]),
        (
            "Can catalog and storefront ship together?",
            Some("review"),
            &[],
        ),
        (
            "Is it safe to deploy the API and the web app together?",
            Some("review"),
            &[],
        ),
    ]);
}

#[test]
fn one_shared_word_does_not_reach_a_workflow() {
    read(&[
        ("Can I trust this website?", None, &[]),
        ("Is this restaurant good?", None, &[]),
        ("Is it safe to drink?", None, &[]),
        ("Is version 3 stable?", None, &[]),
        ("What are the rules of chess?", None, &[]),
        ("What impact did Turing have?", None, &[]),
        ("What happens if I update macOS?", None, &[]),
        ("The meeting after the release was fun", None, &[]),
        ("Write a haiku about autumn", None, &[]),
        ("Can we merge main into my branch?", None, &[]),
        ("Can we have lunch together?", None, &[]),
        ("Can you ship both together", None, &[]),
        (
            "Can the docs and the tool ship together in one package?",
            None,
            &[],
        ),
        ("What changed in the rules of chess?", None, &[]),
        // A request to do it stays one, whatever risk word it carries.
        ("Can we remove the unused import?", Some("implement"), &[]),
        (
            "Add an alert for errors after a release",
            Some("implement"),
            &[],
        ),
        ("Should we support rollback in the API?", Some("plan"), &[]),
        (
            "Rename the field. What does that affect?",
            Some("implement"),
            &[],
        ),
    ]);
}

#[test]
fn an_instruction_after_a_question_is_the_request() {
    let change = Some("implement");
    for (prompt, expected) in [
        (
            "Anything wrong with my changes? Please fix them and add tests",
            change,
        ),
        ("Is my change ok? If not, fix it", change),
        ("Can we merge this? Fix the conflicts first", change),
        ("Can I approve this story? If so, implement it", change),
        ("How do I reproduce this by hand? Then fix it", change),
        ("Is it safe to remove the legacy endpoint? Do it", change),
        ("Can I remove this flag now? Please do it", change),
        ("Is it safe to remove the flag? Go ahead", change),
        ("Are these changes ready? Ship it", None),
        ("Can both ship together? If not, fix the caller", change),
        ("Are my changes good? Commit them", None),
        // A prohibition keeps the question.
        (
            "Is my change ok? Do not change the code, just fix nothing",
            Some("review"),
        ),
        // Work that is stated, not considered.
        (
            "We need to add tax to the total. Which tests will break?",
            change,
        ),
        (
            "I want to fix the login bug, which callers does it affect?",
            change,
        ),
        ("I need to rename Foo to Bar. What breaks?", change),
        // "Safely" bounds a command; only the question asks about impact.
        ("Safely remove the legacy endpoint", None),
        (
            "Can we safely remove the legacy endpoint?",
            Some("investigate"),
        ),
        ("Add a joke endpoint", change),
        ("Write a joke endpoint", change),
        ("Create a haiku generator function", change),
    ] {
        assert_eq!(intent(prompt), expected, "{prompt}");
    }
    assert_ne!(
        intent("Can you safely remove the endpoint?"),
        Some("investigate")
    );
}

#[test]
fn a_release_a_rollback_or_a_check_of_another_kind_is_not_an_operator_question() {
    read(&[
        ("The cursor moves down after the key release", None, &[]),
        ("Latency spikes after the mutex release", None, &[]),
        (
            "Scroll is slow after the new version of the library",
            None,
            &[],
        ),
        (
            "Do I need to roll back the transaction on error?",
            None,
            &[],
        ),
        (
            "Can we roll back the migration in the test database?",
            None,
            &[],
        ),
        (
            "Build fails after upgrading to the new version",
            Some("investigate"),
            &["debugging"],
        ),
        ("Tests fail after the new version of serde", None, &[]),
        ("Is it ok to merge main into this branch?", None, &[]),
        ("Is the branch safe to delete?", None, &[]),
        ("Does this change break anything?", Some("review"), &[]),
        ("How do I reproduce the build locally?", None, &[]),
    ]);
    assert_eq!(
        super::risks(
            "I used to work at Google, help me write a letter",
            "implement"
        ),
        &[] as &[&str]
    );
}

#[test]
fn a_supposed_change_and_an_unknown_cause_name_their_guidance() {
    let named = |prompt: &str| {
        let intent = request(prompt).map_or("none", |r| r.intent);
        (intent, super::risks(prompt, intent))
    };
    for prompt in [
        "We want free shipping from $75 instead of $50. What would that affect?",
        "What would a $75 threshold affect?",
        "Prices should include tax instead of leaving it out. What breaks?",
        "We should return an error instead of null. What breaks?",
    ] {
        assert_eq!(
            named(prompt),
            ("investigate", vec!["change-impact"]),
            "{prompt}"
        );
    }
    for prompt in [
        "Orders of exactly $50 are charged for shipping but should ship free. Find out why and fix it.",
        "Figure out why the invoice is empty and fix it",
    ] {
        assert_eq!(named(prompt), ("implement", vec!["debugging"]), "{prompt}");
    }
    // What a failure affects is no change, and neither a reason nor a fix alone is a diagnosis.
    for prompt in [
        "What would this outage affect?",
        "What would this error affect?",
        "What does the discount affect?",
        "Find out why we chose Redis",
        "Customers are charged twice instead of once. What does that affect?",
        "Why does the total show 0 instead of 50? What is affected?",
        "Add a fix-it button and work out why users want it",
        "Fix the typo in the README",
    ] {
        let (_, risks) = named(prompt);
        assert!(risks.is_empty(), "{prompt}: {risks:?}");
    }
}
