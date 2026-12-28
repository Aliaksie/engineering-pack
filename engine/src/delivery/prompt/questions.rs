//! Questions people ask about a change without naming a command or an artifact: may I approve
//! it, what does it affect, can I trust the tests, should we roll back. Each reading needs two
//! signals, such as a release and a symptom after it; one alone names nothing.
use super::{ARTIFACTS, CHANGES, CONDITIONS, OPENERS, Subject, starts, subject};

const TESTS: &[&str] = &["test", "tests", "suite"];
/// What a question about changing something wants to do to it.
const ALTERS: &[&str] = &[
    "change",
    "changing",
    "changed",
    "rename",
    "renaming",
    "remove",
    "removing",
    "delete",
    "deleting",
    "drop",
    "dropping",
    "replace",
    "replacing",
    "raise",
    "raising",
    "lower",
    "lowering",
    "increase",
    "decrease",
    "move",
    "moving",
    "deprecate",
];
const EFFECTS: &[&str] = &[
    "affect", "affects", "affected", "impact", "impacted", "break", "breaks",
];
/// What was put into use.
const RELEASES: &[&str] = &[
    "deploy",
    "deployed",
    "deployment",
    "released",
    "rollout",
    "canary",
];
/// What an operator sees go wrong after it.
const SYMPTOMS: &[&str] = &[
    "error",
    "errors",
    "alert",
    "alerts",
    "latency",
    "timeout",
    "timeouts",
    "fail",
    "fails",
    "failed",
    "failing",
    "failures",
    "crash",
    "crashes",
    "crashing",
    "broken",
    "down",
    "unhealthy",
    "slow",
    "slower",
];

/// "The deploy", "this morning's release", "the new version"; not "the key release",
/// "version 3" or "the new version of the library", which nobody rolled out.
fn names_release(words: &[String]) -> bool {
    const BEFORE: &[&str] = &[
        "the", "this", "that", "last", "latest", "new", "our", "s", "a", "after", "since", "is",
    ];
    let plain = |at: usize| match words[at].as_str() {
        "release" => at == 0 || BEFORE.contains(&words[at - 1].as_str()),
        "version" => {
            at > 0
                && matches!(words[at - 1].as_str(), "new" | "latest")
                && words.get(at + 1).is_none_or(|w| w != "of")
        }
        word => RELEASES.contains(&word),
    };
    !has(words, &["upgrade", "upgraded", "upgrading"]) && (0..words.len()).any(plain)
}

fn has(words: &[String], names: &[&str]) -> bool {
    words.iter().any(|w| names.contains(&w.as_str()))
}

fn contains(words: &[String], phrase: &[&str]) -> bool {
    (0..words.len()).any(|at| starts(&words[at..], phrase))
}

fn leads(words: &[String], names: &[&str]) -> bool {
    words.first().is_some_and(|w| names.contains(&w.as_str()))
}

/// Whether a clause leads with changing something that exists.
pub(super) fn alters(words: &[String]) -> bool {
    leads(words, ALTERS)
}

/// What a clause asks leave for: "approve this story" in "ok, can I approve this story".
/// "Can we" also opens a polite request, so the callers name the verbs that ask.
fn permission(mut words: &[String]) -> Option<(&str, &[String])> {
    loop {
        if leads(words, &["can", "could", "should", "may", "shall"])
            && let Some(who @ ("i" | "we")) = words.get(1).map(String::as_str)
        {
            return Some((who, &words[2..]));
        }
        let opener = OPENERS.iter().find(|opener| starts(words, opener))?;
        words = &words[opener.len()..];
    }
}

/// "What does that affect?", "what happens if we rename it", "is it safe to remove…", "will
/// removing it break anything"; not "what impact did it have".
pub(super) fn asks_impact(raw: &[String], words: &[String]) -> bool {
    let effect = has(words, EFFECTS);
    let noun = has(words, &["impact"]) && contains(words, &["did"]);
    let safe_to = (0..words.len())
        .any(|at| starts(&words[at..], &["safe", "to"]) && leads(&words[at + 2..], ALTERS));
    leads(words, &["what", "who", "which"]) && effect && !noun
        || starts(words, &["what", "happens"]) && has(words, ALTERS)
        || leads(words, &["does", "do", "will", "would", "could", "can"])
            && effect
            && has(words, ALTERS)
        || leads(words, &["is", "are", "would"]) && safe_to && !has(words, &["branch", "branches"])
        || permission(raw).is_some_and(|(who, rest)| {
            who == "i" && leads(rest, &["remove", "delete", "drop", "rename"])
                || leads(rest, &["safely"]) && leads(&rest[1..], ALTERS)
        })
}

/// "Should we roll back?", "do we need to roll back", not "should we support rollback".
fn asks_rollback(raw: &[String], words: &[String]) -> bool {
    let rolls = |rest: &[String]| {
        starts(rest, &["roll", "back"])
            || leads(rest, &["rollback"])
            || leads(rest, &["revert"]) && names_release(rest)
    };
    // A transaction or a test database is rolled back by code, not by an operator.
    let code = has(
        words,
        &[
            "transaction",
            "transactions",
            "savepoint",
            "test",
            "error",
            "failure",
            "exception",
        ],
    );
    !code
        && (permission(raw).is_some_and(|(_, rest)| rolls(rest))
            || leads(words, &["do", "is", "should"])
                && (contains(words, &["to", "roll", "back"])
                    || contains(words, &["to", "rollback"])
                    || contains(words, &["be", "rolled", "back"])))
}

/// "Can these two changes ship together?", "is it safe to release both together?": whether
/// separate work fits, not a request to deliver it and not what one package contains. Read over
/// the whole clause, whose "and" joins what is to ship ("can the API and the app ship together").
pub(super) fn asks_together(raw: &[String], words: &[String]) -> bool {
    const SHIPS: &[&str] = &[
        "ship", "release", "deploy", "shipped", "released", "deployed",
    ];
    let packaging = has(
        words,
        &["package", "bundle", "binary", "image", "installer"],
    );
    let asked = permission(raw).is_some_and(|(_, rest)| leads(rest, SHIPS))
        || leads(words, &["can", "could", "may", "is", "are"])
            && words.get(1).is_none_or(|who| who != "you");
    asked && !packaging && has(words, &["together"]) && has(words, SHIPS)
}

/// "Which rules changed?", "what changed in the refund rules": a rule that already says
/// something else.
fn asks_changed_rule(words: &[String]) -> bool {
    leads(words, &["what", "which"])
        && has(words, &["rule", "rules"])
        && has(words, &["changed"])
        && !contains(words, &["rules", "of"])
}

/// Something went wrong after a release ("errors went up after the deploy"), or a question
/// whether the released version is healthy.
fn after_release(words: &[String]) -> bool {
    // A failing build or test suite is diagnosed in the code, whatever came before it.
    if has(words, TESTS) || has(words, &["build", "builds", "lint"]) {
        return false;
    }
    let since = words
        .iter()
        .position(|w| matches!(w.as_str(), "after" | "since" | "following"));
    let signal = since.is_some_and(|at| {
        names_release(&words[at..])
            && (has(&words[..at], SYMPTOMS) || has(&words[..at], &["health"]))
    });
    let health = leads(words, &["is", "are", "how"])
        && names_release(words)
        && has(words, &["healthy", "unhealthy", "stable", "degraded"]);
    let broke = leads(words, &["did"]) && names_release(words) && has(words, EFFECTS);
    signal || health || broke
}

/// "This used to work", "login no longer works", "it stopped working".
fn worked_before(words: &[String]) -> bool {
    // "I used to work at…" is about the person.
    !leads(words, &["i", "we"])
        && [
            &["used", "to", "work"][..],
            &["no", "longer", "works"],
            &["no", "longer", "work"],
            &["stopped", "working"],
            &["worked", "before"],
            &["worked", "until"],
            &["worked", "yesterday"],
            &["work", "anymore"],
        ]
        .iter()
        .any(|phrase| contains(words, phrase))
}

/// "Search doesn't work anymore": a noun that is also a request verb leads a report.
pub(super) fn reports_lost(words: &[String]) -> bool {
    words
        .get(1)
        .is_some_and(|w| matches!(w.as_str(), "doesn" | "no" | "stopped" | "used" | "worked"))
        && worked_before(words)
}

/// Whether tests would notice a defect: "can I trust these tests", "do our tests catch it".
fn asks_credibility(raw: &[String], words: &[String]) -> bool {
    has(words, TESTS)
        && !has(words, &["framework", "runner", "library", "input"])
        && (permission(raw).is_some_and(|(_, rest)| leads(rest, &["trust", "rely"]))
            || leads(words, &["do", "does", "would", "will"])
                && has(
                    words,
                    &["catch", "catches", "detect", "detects", "notice", "prove"],
                )
            || leads(words, &["are", "is", "how"])
                && has(words, &["trustworthy", "meaningful", "reliable"])
            || leads(words, &["would", "will"]) && has(words, &["fail"])
            || starts(words, &["how", "good"])
            || contains(words, &["any", "good"])
            || contains(words, &["good", "enough"]))
}

/// Steps a person can follow: "how do I reproduce this", "steps to check it manually".
fn asks_steps(words: &[String]) -> bool {
    let without = words
        .iter()
        .position(|w| w == "without")
        .is_some_and(|at| has(&words[at..], &["code", "source"]));
    let by_hand = without || has(words, &["manually"]) || contains(words, &["by", "hand"]);
    let checks = has(words, &["check", "test", "verify", "retest", "try"]);
    let how = leads(words, &["how"])
        && words.get(1).is_some_and(|w| {
            matches!(
                w.as_str(),
                "do" | "can" | "could" | "should" | "would" | "to"
            )
        });
    let steps = leads(words, &["give", "what", "list", "steps"]) && has(words, &["steps"]);
    let shown = starts(words, &["walk", "me", "through"]);
    // Running or building something is an operation, not a check of behavior.
    let operates = has(
        words,
        &["build", "image", "container", "trigger", "environment"],
    );
    !operates
        && (how || steps || shown)
        && (has(words, &["reproduce", "reproducing"]) || by_hand && checks)
}

/// The intent of a clause that opens as a question. `raw` still has its openers.
pub(super) fn asked(raw: &[String], words: &[String]) -> Option<&'static str> {
    let artifact = has(words, ARTIFACTS);
    let change = artifact || has(words, CHANGES);
    // "Can I approve it" and "would you approve it" both ask for an assessment first.
    let rest = permission(raw).map_or(words, |(_, rest)| rest);
    let approves = leads(rest, &["approve"]) || starts(rest, &["sign", "off"]);
    let product = subject(rest) == Subject::Product;
    let detail = leads(words, &["does", "do", "has", "have"])
        && has(words, &["enough", "missing", "clear", "complete"]);
    if product && (approves || detail) {
        return Some("story");
    }
    if approves && change {
        return Some("review");
    }
    if let Some((_, rest)) = permission(raw) {
        // "Can we merge main into my branch?" asks for a Git operation.
        let merges = leads(rest, &["merge"])
            && (change || has(rest, &["this", "it"]))
            && !has(rest, &["into"]);
        if merges {
            return Some("review");
        }
    }
    let this_change = ["this", "my", "the", "these"]
        .iter()
        .any(|the| CHANGES.iter().any(|change| contains(words, &[the, change])));
    let verdict = (artifact || this_change)
        && has(words, &["safe", "ready", "ok", "okay", "good", "risky"])
        || contains(words, &["safe", "to", "merge"]);
    let wrong = leads(words, &["anything"]) && has(words, &["wrong", "risky"]) && this_change;
    let git = has(words, &["into", "delete", "remove"]);
    let breaks = leads(words, &["does", "do", "will", "would", "could", "can"])
        && (artifact || this_change)
        && has(words, EFFECTS);
    if (leads(words, &["is", "are"]) && verdict && !git || wrong || breaks)
        && subject(words) == Subject::Code
    {
        return Some("review");
    }
    if asks_credibility(raw, words) && !change {
        return Some("verify");
    }
    if asks_steps(words) {
        return Some("explore");
    }
    let released = leads(words, &["is", "are", "how", "did"]) && after_release(words);
    let rules = leads(words, &["what", "which"])
        && has(words, &["rule", "rules"])
        && !contains(words, &["rules", "of"]);
    (asks_rollback(raw, words) || released || rules || asks_impact(raw, words))
        .then_some("investigate")
}

/// A statement that reports a regression or trouble after a release, which asks for diagnosis.
pub(super) fn reports_trouble(words: &[String]) -> bool {
    !leads(words, CONDITIONS) && (worked_before(words) || after_release(words))
}

/// The risks that select the guidance for these questions. `clauses` are the whole request:
/// an impact question names its change in another clause ("raise the limit. What breaks?").
pub(super) fn risks(clauses: &[Vec<String>], intent: &str) -> Vec<&'static str> {
    let any = |reads: &dyn Fn(&[String], &[String]) -> bool| {
        clauses
            .iter()
            .any(|clause| super::parts(clause).any(|part| reads(part, super::skip_openers(part))))
    };
    let mut found = Vec::new();
    if any(&|_, words| worked_before(words)) {
        found.push("regression");
    }
    if intent == "investigate" {
        if any(&asks_rollback) {
            found.push("rollback");
        } else if any(&|_, words| after_release(words)) {
            found.push("rollout");
        }
        // "What would that affect?" asks about something not done yet, unless a failure is named.
        let failure = clauses
            .iter()
            .any(|clause| has(clause, super::FAILURES) || has(clause, &["bug", "outage"]));
        let supposed = |raw: &[String], words: &[String]| {
            !failure
                && has(words, &["would"])
                && !has(words, &["error", "errors"])
                && asks_impact(raw, words)
        };
        // "We want X instead of Y"; "it shows X instead of Y" reports a defect.
        let wished = |clause: &[String]| {
            contains(clause, &["instead", "of"])
                && has(clause, &["want", "like", "should", "must", "if"])
        };
        let named = clauses.iter().any(|clause| {
            has(clause, ALTERS) || contains(clause, &["goes", "from"]) || !failure && wished(clause)
        });
        if any(&asks_impact) && (named || any(&supposed))
            || any(&|_, words| asks_changed_rule(words))
        {
            found.push("change-impact");
        }
    }
    // "Find out why and fix it": the cause is still to be found, whatever the symptom is called.
    let words = clauses.concat();
    let seeks_cause = ["find", "figure", "work"].iter().any(|verb| {
        (0..words.len())
            .any(|at| starts(&words[at..], &[verb, "out", "why"]) && has(&words[at..], &["fix"]))
    });
    if intent == "implement" && seeks_cause {
        found.push("debugging");
    }
    if matches!(intent, "verify" | "review") && any(&asks_credibility) {
        found.push("test-credibility");
    }
    found
}

/// What a clause after a question tells to do about it: "do it" and "go ahead" make the change
/// asked about, "ship it" and "commit them" are deliveries no guidance here covers.
pub(super) enum Then {
    Change,
    Deliver,
}

pub(super) fn then(raw: &[String], words: &[String]) -> Option<Then> {
    let it = |at: usize| {
        words
            .get(at)
            .is_some_and(|w| matches!(w.as_str(), "it" | "them" | "this" | "that" | "these"))
    };
    if words.is_empty() && contains(raw, &["go", "ahead"]) || leads(words, &["do"]) && it(1) {
        Some(Then::Change)
    } else if leads(words, &["ship", "commit", "push", "merge", "deploy"]) && it(1) {
        Some(Then::Deliver)
    } else {
        None
    }
}
