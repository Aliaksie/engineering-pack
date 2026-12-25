//! Test changes that weaken what a suite checks: a test skipped or focused so others stop
//! running, a test or a test file removed, an assertion removed, commented out or replaced by
//! a weaker one, an assertion whose expected value was rewritten. Read from the hunks a change
//! makes against its base revision, only in test code: a file that is a test by its folder or
//! name, or what follows `#[cfg(test)]` in a Rust file. A table of runner and assertion
//! spellings decides; no model call, and a framework the table does not know is not reported
//! rather than guessed.
//!
//! Each finding is `{rule, line?, message}`; `line` is the line in the new file the change is
//! at. A moved test or assertion, one removed in one place of the file and added in another,
//! is no finding.
use crate::debt::{Hunk, code, excerpt};
use crate::standards::change::test_file;
use serde_json::{Value, json};

mod expectation;

/// Spellings that keep a test from running.
pub const SKIPS: &[&str] = &[
    "#[ignore",
    "it.skip(",
    "describe.skip(",
    "test.skip(",
    "suite.skip(",
    "context.skip(",
    "xit(",
    "xdescribe(",
    "xtest(",
    "xcontext(",
    "@Disabled",
    "@Ignore",
    "[Ignore",
    "[Fact(Skip",
    "@pytest.mark.skip",
    "@pytest.mark.xfail",
    "@unittest.skip",
    "@unittest.expectedFailure",
    "pytest.skip(",
    "t.Skip(",
    "t.SkipNow(",
    "t.Skipf(",
    "this.skip(",
    "{ skip: true }",
];

/// Spellings that run one test and so keep the others in its file from running.
const FOCUS: &[&str] = &[
    "it.only(",
    "describe.only(",
    "test.only(",
    "context.only(",
    "suite.only(",
    "fit(",
    "fdescribe(",
    "{ only: true }",
];

/// How a line declares a test, by its start.
const DECLARATIONS: &[&str] = &[
    "#[test]",
    "#[tokio::test",
    "#[rstest",
    "#[test_case",
    "it(",
    "test(",
    "it.each",
    "test.each",
    "it.concurrent(",
    "test.concurrent(",
    "it.skip(",
    "test.skip(",
    "it.only(",
    "test.only(",
    "xit(",
    "xtest(",
    "fit(",
    "it \"",
    "it '",
    "test \"",
    "test '",
    "def test_",
    "async def test_",
    "@ParameterizedTest",
    "@RepeatedTest",
    "@TestFactory",
    "@TestTemplate",
    "[Test]",
    "[TestMethod",
    "[TestCase",
    "[Fact",
    "[Theory",
    "func Test",
];

/// Assertions that compare with an expected value or outcome; any other assertion only says
/// something holds, which more results satisfy.
const EXACT: &[&str] = &[
    "assert_eq!",
    "assert_ne!",
    "assert_matches!",
    "matches!(",
    "assertEquals(",
    "assertEqual(",
    "assertNotEqual",
    "assertArrayEquals(",
    "assertSame(",
    "assertIs(",
    "assertIn(",
    "assertDictEqual(",
    "assertListEqual(",
    "assertCountEqual(",
    "assertRaises",
    "assertThrows(",
    "isEqualTo(",
    "containsExactly",
    "hasSize(",
    ".equal(",
    ".equals(",
    ".eql(",
    "deepEqual(",
    "strictEqual(",
    "toEqual(",
    "toStrictEqual(",
    "toBe(",
    "toHaveLength(",
    "toMatchObject(",
    "toThrow(",
    "toHaveBeenCalledWith(",
    "toHaveBeenCalledTimes(",
    "toMatchSnapshot(",
    "toMatchInlineSnapshot(",
    "Equal(",
    "EqualValues(",
    "ErrorIs(",
    " == ",
    " != ",
];

fn identifier(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Whether `text` holds `token` with no identifier character or `.` right before it, so
/// `xit(` is not found in `exit(` nor `it.skip(` in `unit.skip(`.
fn holds(text: &str, token: &str) -> bool {
    text.match_indices(token).any(|(at, _)| {
        !text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| identifier(c) || c == '.')
    })
}

/// Whether a trimmed line is a comment: `//`, `/*`, `*`, `--`, `<!--` or `#` other than a
/// Rust attribute.
fn comment(line: &str) -> bool {
    ["//", "/*", "*", "--", "<!--"]
        .iter()
        .any(|prefix| line.starts_with(prefix))
        || (line.starts_with('#') && !line.starts_with("#[") && !line.starts_with("#!["))
}

/// The text of a comment line without its comment opener.
fn uncommented(line: &str) -> &str {
    ["//", "/*", "#", "--", "<!--", "*"]
        .iter()
        .find_map(|prefix| line.strip_prefix(prefix))
        .unwrap_or(line)
        .trim()
}

/// A line that states an assertion: `assert…`, `expect(`, `.should`, testify `require.`.
pub fn asserts(line: &str) -> bool {
    let line = line.trim();
    if comment(line) {
        return false;
    }
    ["assert", "Assert", "expect(", ".should", "require."]
        .iter()
        .any(|token| line.contains(token))
}

fn exact(line: &str) -> bool {
    let line = code(line.trim());
    asserts(&line) && EXACT.iter().any(|token| line.contains(token))
}

/// Whether a line declares a test.
pub fn declares(line: &str) -> bool {
    let line = line.trim();
    DECLARATIONS.iter().any(|start| line.starts_with(start))
        || line
            .strip_prefix("@Test")
            .is_some_and(|rest| !rest.starts_with(identifier))
}

/// The skip or focus spelling a line adds, and whether it focuses.
pub(crate) fn skip(line: &str) -> Option<(&'static str, bool)> {
    let line = line.trim();
    if comment(line) {
        return None;
    }
    let outside = code(line);
    SKIPS
        .iter()
        .find(|token| holds(&outside, token))
        .map(|token| (*token, false))
        .or_else(|| {
            FOCUS
                .iter()
                .find(|token| holds(&outside, token))
                .map(|token| (*token, true))
        })
}

/// The first line of test code in `file`, whose current content is `content`: 0 for a test
/// file, the `#[cfg(test)]` line of a Rust file, `None` for a file with no test code.
pub fn region(file: &str, content: &str) -> Option<usize> {
    if test_file(file) {
        return Some(0);
    }
    if !file.ends_with(".rs") {
        return None;
    }
    content
        .lines()
        .position(|line| line.trim_start().starts_with("#[cfg(test)]"))
        .map(|index| index + 1)
}

/// The line a hunk is at in the new file: its first added line, or where it removed lines.
fn line_of(hunk: &Hunk) -> usize {
    hunk.added.first().map_or(hunk.at.max(1), |(line, _)| *line)
}

/// A removed test's line to quote: the declaration, or the line after an attribute.
fn named(removed: &[String], at: usize) -> &str {
    let line = removed[at].trim();
    let attribute = line.starts_with("#[") || line.starts_with('@') || line.starts_with('[');
    match removed.get(at + 1) {
        Some(next) if attribute && !next.trim().is_empty() => next.trim(),
        _ => line,
    }
}

/// What a change does to the tests in `file`, from its `hunks` against the base and its
/// current `content`. Nothing for a file with no test code.
pub fn findings(file: &str, content: &str, hunks: &[Hunk]) -> Vec<Value> {
    let Some(start) = region(file, content) else {
        return Vec::new();
    };
    let rewritten = expectation::findings(file, content, start, hunks);
    let hunks: Vec<&Hunk> = hunks.iter().filter(|hunk| hunk.at >= start).collect();
    let mut found = Vec::new();
    // Skips: a line the change adds, unless the same line was removed (moved or re-indented).
    let removed: Vec<&str> = hunks
        .iter()
        .flat_map(|hunk| hunk.removed.iter().map(|line| line.trim()))
        .collect();
    for hunk in &hunks {
        for (line, text) in &hunk.added {
            let Some((token, focus)) = skip(text) else {
                continue;
            };
            if removed.contains(&text.trim()) {
                continue;
            }
            let message = if focus {
                format!(
                    "runs only this test with {token}, so the others stop running: {}",
                    excerpt(text.trim())
                )
            } else {
                format!("skips a test with {token}: {}", excerpt(text.trim()))
            };
            found.push(json!({"rule": "skipped-test", "line": line, "message": message}));
        }
    }
    // Removed tests: fewer declarations across the file than before.
    let count = |lines: &mut dyn Iterator<Item = &str>| lines.filter(|l| declares(l)).count();
    let lost_tests = |hunk: &Hunk| {
        count(&mut hunk.removed.iter().map(String::as_str))
            .saturating_sub(count(&mut hunk.added.iter().map(|(_, l)| l.as_str())))
    };
    let removed_tests: usize = hunks
        .iter()
        .map(|h| count(&mut h.removed.iter().map(String::as_str)))
        .sum();
    let added_tests: usize = hunks
        .iter()
        .map(|h| count(&mut h.added.iter().map(|(_, l)| l.as_str())))
        .sum();
    let tests_lost = removed_tests.saturating_sub(added_tests);
    if tests_lost > 0
        && let Some(hunk) = hunks.iter().find(|hunk| lost_tests(hunk) > 0)
    {
        let at = hunk
            .removed
            .iter()
            .position(|line| declares(line))
            .unwrap_or(0);
        found.push(json!({
            "rule": "removed-test",
            "line": line_of(hunk),
            "message": format!(
                "removes {tests_lost} test(s): {}",
                excerpt(named(&hunk.removed, at))
            ),
        }));
    }
    // Assertions, in hunks that remove no test: a test removed takes its assertions along.
    let mut commented = 0;
    let (mut lost, mut kept) = (0, 0);
    let mut first_loss = None;
    for hunk in hunks
        .iter()
        .filter(|hunk| tests_lost == 0 || lost_tests(hunk) == 0)
    {
        let gone: Vec<&str> = hunk
            .removed
            .iter()
            .map(|line| line.trim())
            .filter(|line| asserts(line))
            .collect();
        let mut here = 0;
        for (line, text) in &hunk.added {
            let text = text.trim();
            if comment(text) && gone.contains(&uncommented(text)) {
                here += 1;
                found.push(json!({"rule": "loosened-assertion", "line": line, "message": format!("comments out an assertion: {}", excerpt(text))}));
            }
        }
        let added: Vec<&(usize, String)> = hunk
            .added
            .iter()
            .filter(|(_, line)| asserts(line))
            .collect();
        let exact_gone: Vec<&&str> = gone.iter().filter(|line| exact(line)).collect();
        let exact_kept = added.iter().filter(|(_, line)| exact(line)).count();
        let weaker = exact_gone.len().saturating_sub(exact_kept);
        for (line, text) in added.iter().filter(|(_, line)| !exact(line)).take(weaker) {
            found.push(json!({
                "rule": "loosened-assertion",
                "line": line,
                "message": format!(
                    "replaces an exact assertion with a weaker one: {} (was: {})",
                    excerpt(text.trim()),
                    excerpt(exact_gone[0])
                ),
            }));
        }
        commented += here;
        lost += gone.len();
        kept += added.len();
        if first_loss.is_none() && gone.len() > added.len() + here {
            first_loss = Some((line_of(hunk), gone[0].to_owned()));
        }
    }
    let missing = lost.saturating_sub(kept + commented);
    if missing > 0
        && let Some((line, text)) = first_loss
    {
        found.push(json!({
            "rule": "removed-assertion",
            "line": line,
            "message": format!("removes {missing} assertion(s): {}", excerpt(&text)),
        }));
    }
    found.extend(rewritten);
    found
}

/// The finding for deleting test file `file`, whose content at the base was `earlier`: none
/// for a file that is no test or declares none (a fixture, a helper).
pub fn deleted(file: &str, earlier: &str) -> Option<Value> {
    if !test_file(file) {
        return None;
    }
    let tests = earlier.lines().filter(|line| declares(line)).count();
    (tests > 0).then(|| {
        json!({
            "rule": "deleted-test-file",
            "message": format!("deletes a test file with {tests} test(s)"),
        })
    })
}

#[cfg(test)]
mod tests;
