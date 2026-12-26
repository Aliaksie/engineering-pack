use super::super::findings;
use crate::debt::Hunk;
use serde_json::Value;

/// The hunks from `old` to `new`, as a line diff with no context gives them.
fn hunks(old: &str, new: &str) -> Vec<Hunk> {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    let mut common = vec![vec![0; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] = if old[i] == new[j] {
                common[i + 1][j + 1] + 1
            } else {
                common[i + 1][j].max(common[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut found = Vec::new();
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let mut hunk = Hunk::default();
        let from = j;
        while (i < old.len() || j < new.len())
            && !(i < old.len() && j < new.len() && old[i] == new[j])
        {
            if j == new.len() || (i < old.len() && common[i + 1][j] >= common[i][j + 1]) {
                hunk.removed.push(old[i].to_owned());
                i += 1;
            } else {
                hunk.added.push((j + 1, new[j].to_owned()));
                j += 1;
            }
        }
        hunk.at = if hunk.added.is_empty() {
            from
        } else {
            from + 1
        };
        found.push(hunk);
    }
    found
}

fn found(file: &str, old: &str, new: &str) -> Vec<Value> {
    findings(file, new, &hunks(old, new))
}

/// The one finding of rewriting `from` to `to` in `file`, as its line and message.
fn rewritten(file: &str, old: &str, from: &str, to: &str) -> (u64, String) {
    assert!(old.contains(from), "{from}");
    let found = found(file, old, &old.replacen(from, to, 1));
    assert_eq!(found.len(), 1, "{file}: {found:?}");
    assert_eq!(found[0]["rule"], "changed-expectation");
    (
        found[0]["line"].as_u64().unwrap(),
        found[0]["message"].as_str().unwrap().to_owned(),
    )
}

const DURATION: &str = "import test from 'node:test';

test('formats hours', () => {
  assert.equal(formatDuration(3600), '1h 00m');
});

test('formats minutes', () => {
  assert.equal(formatDuration(60), '1m');
});
";

const RUST: &str = "fn f() {}

#[cfg(test)]
mod tests {
    #[test]
    fn formats_hours() {
        assert_eq!(
            format_duration(3600, Style { short: true }),
            \"1h 00m\",
            \"an hour\"
        );
        assert_eq!(2, parts().len());
        assert!(total() == 3, \"total\");
    }
}
";

#[test]
fn a_rewritten_expected_value_names_the_line_and_both_values() {
    assert_eq!(
        rewritten("test/duration.test.js", DURATION, "'1h 00m'", "'1h 0m'"),
        (
            4,
            "changes the value a test expects of formatDuration(3600): '1h 0m' (was: '1h 00m')"
                .to_owned()
        )
    );
}

#[test]
fn rust_takes_the_only_literal_operand_as_expected_on_either_side() {
    let file = "src/duration.rs";
    let (line, message) = rewritten(file, RUST, "\"1h 00m\"", "\"1h 0m\"");
    assert_eq!(line, 9);
    assert!(
        message.ends_with("\"1h 0m\" (was: \"1h 00m\")"),
        "{message}"
    );
    assert_eq!(rewritten(file, RUST, "(2, parts", "(1, parts").0, 12);
    assert_eq!(rewritten(file, RUST, "== 3", "== 4").0, 13);
    // Neither operand is the expected one.
    let old = "#[test]\nfn a() {\n    assert_eq!(one(), two(1));\n    assert_eq!(1, 2);\n}\n";
    let new = old.replace("two(1)", "two(2)").replace("1, 2", "1, 1");
    assert!(found("tests/a.rs", old, &new).is_empty());
}

#[test]
fn only_the_expectation_is_reported_beside_a_move_and_a_new_message() {
    let old = "#[test]
fn a() {
    assert_eq!(first(), \"one\");
    prepare();
    assert_eq!(second(), \"two\", \"the second\");
    assert_eq!(third(), \"three\");
}
";
    let new = "#[test]
fn a() {
    prepare();
    assert_eq!(first(), \"one\");
    assert_eq!(second(), \"two\", \"another message\");
    assert_eq!(third(), \"3\");
}
";
    let found = found("tests/a.rs", old, new);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["line"], 6);
}

#[test]
fn an_edit_outside_the_expected_operand_is_no_finding() {
    let file = "test/duration.test.js";
    for (from, to) in [
        // The actual expression, the assertion, the layout and the quotes.
        (
            "formatDuration(3600), '1h 00m'",
            "formatDuration(3601), '1h 01m'",
        ),
        (
            "assert.equal(formatDuration(3600)",
            "assert.strictEqual(formatDuration(3600)",
        ),
        (
            "(formatDuration(3600), '1h 00m')",
            "(\n    formatDuration(3600),\n    '1h 00m',\n  )",
        ),
        ("'1h 00m'", "\"1h 00m\""),
        ("'1h 00m'", "`1h 00m`"),
        ("'1h 00m'", "'1h 00m', 'an hour'"),
        ("'1h 00m'", "expected"),
    ] {
        let new = DURATION.replacen(from, to, 1);
        assert_ne!(new, DURATION);
        assert_eq!(found(file, DURATION, &new), Vec::<Value>::new(), "{to}");
    }
}

#[test]
fn assertion_text_in_a_string_or_comment_is_no_finding() {
    for line in [
        "  // assert.equal(f(1), 'a');",
        "  /* assert.equal(f(1), 'a'); */",
        "  const text = \"assert.equal(f(1), 'a');\";",
        "  const text = `\n  assert.equal(f(1), 'a');\n`;",
    ] {
        let old = format!("test('a', () => {{\n{line}\n}});\n");
        let new = old.replace("'a')", "'b')");
        assert_ne!(old, new);
        assert!(found("a.test.js", &old, &new).is_empty(), "{line}");
    }
    // Quotes in a regular expression open no string.
    let old = "test('a', () => {\n  f(/['\"`]/);\n  assert.equal(f(1), 'a');\n});\n";
    assert_eq!(rewritten("a.test.js", old, "(1), 'a'", "(1), 'b'").0, 3);
}

#[test]
fn an_expectation_in_an_added_test_is_no_finding() {
    let old = "test('adds', () => {\n  const got = add(1, 2);\n  assert.equal(got, 3);\n});\n";
    // Beside the existing test, and in its place.
    let beside = format!(
        "{}{old}",
        old.replace("adds", "adds more").replace('3', "4")
    );
    assert!(found("a.test.js", old, &beside).is_empty());
    // The same steps before it, a title on its own line, and the same title in another group.
    for (from, to) in [
        (
            "test('adds', () => {\n  const got",
            "test('adds none', () => {\n  const got",
        ),
        ("test(\n  'adds',", "test(\n  'adds none',"),
        (
            "describe('A', () => {\ntest('adds',",
            "describe('B', () => {\ntest('adds',",
        ),
    ] {
        let old = old.replacen("test('adds', () => {\n  const got", from, 1);
        let new = old.replacen(from, to, 1).replace(", 3)", ", 4)");
        assert_ne!(old, new);
        assert!(found("a.test.js", &old, &new).is_empty(), "{to}");
    }
    let instead =
        "test('multiplies', () => {\n  const got = mul(2, 2);\n  assert.equal(got, 4);\n});\n";
    assert!(found("a.test.js", old, instead).is_empty());
}

#[test]
fn a_test_renamed_with_its_expectation_is_still_that_test() {
    let old = "test('gives 1h 00m', () => {\n  assert.equal(f(3600), '1h 00m');\n});\n";
    let new = old.replace("1h 00m", "1h 0m");
    let found = found("a.test.js", old, &new);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["line"], 2);
}

#[test]
fn a_test_renamed_apart_from_its_value_is_still_that_test_on_evidence() {
    let file = "test/duration.test.js";
    // Another assertion of the test stays as it was.
    let old = "test('pads minutes', () => {
  const got = f();
  assert.equal(got.long, '1h 00m');
  assert.equal(got.short, '1h');
});
";
    let new = old
        .replace("pads minutes", "shows minutes")
        .replace("1h 00m", "1h 0m");
    let kept = found(file, old, &new);
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0]["line"], 3);
    // The asserted call names its own input.
    let new = DURATION
        .replace("formats hours", "shows hours")
        .replace("1h 00m", "1h 0m");
    let called = found(file, DURATION, &new);
    assert_eq!(called.len(), 1, "{called:?}");
    assert_eq!(called[0]["rule"], "changed-expectation");
    // The earlier test is still there, so the other one is an added test.
    let added = format!("{new}{DURATION}");
    assert!(found(file, DURATION, &added).is_empty());
}

#[test]
fn matchers_and_operand_orders_across_libraries() {
    for (file, line, from, to) in [
        ("a.test.ts", "expect(f(1)).toBe(3);", "3", "4"),
        (
            "a.test.ts",
            "await expect(f(1)).resolves.toEqual({ a: [1, 'x'] });",
            "'x'",
            "'y'",
        ),
        (
            "a.test.ts",
            "expect(f(1)).not.toMatch(/a\\/b/i);",
            "a\\",
            "c\\",
        ),
        (
            "a.test.ts",
            "expect(f(1)).to.equal(3, 'message');",
            "3",
            "4",
        ),
        (
            "a.test.ts",
            "expect(f(1)).toMatchInlineSnapshot(`\n  one\n`);",
            "one",
            "two",
        ),
        (
            "ATest.java",
            "assertEquals(3, f(1), \"message\");",
            "3",
            "4",
        ),
        (
            "ATest.java",
            "assertThat(f(1)).as(\"f\").isEqualTo(\"a\");",
            "\"a\"",
            "\"b\"",
        ),
        (
            "a_test.go",
            "assert.Equal(t, \"a\", f(1))",
            "\"a\"",
            "\"b\"",
        ),
        ("test_a.py", "assert f(1) == 'a', 'message'", "'a'", "'b'"),
        (
            "test_a.py",
            "self.assertEqual(f(1), {'a': None})",
            "None",
            "True",
        ),
        ("a_spec.rb", "expect(f(1)).to eq(3)", "3", "4"),
        ("ATests.cs", "Assert.Equal(3, F(1));", "3", "4"),
        ("ATest.java", "assertEquals(\"size\", 3, f(1));", "3", "4"),
        (
            "ATest.java",
            "assertEquals(\"a\", f(1), () -> \"who\");",
            "\"a\"",
            "\"b\"",
        ),
        ("test_a.py", "assert f(1) == b'a'", "'a'", "'b'"),
    ] {
        let old = format!("before();\n{line}\nafter();\n");
        let file = format!("tests/{file}");
        let (_, message) = rewritten(&file, &old, from, to);
        assert!(message.contains("(1): "), "{message}");
        assert!(message.contains("(was: "), "{message}");
    }
    // A JUnit 4 message is not the expected value.
    let old = "assertEquals(\"message\", want, f(1));\n";
    let new = old.replace("message", "another");
    assert!(found("tests/ATest.java", old, &new).is_empty());
}

#[test]
fn a_long_value_is_cut_where_it_changed() {
    let old = format!("assert.equal(f(1), '{}one');\n", "x".repeat(200));
    let (_, message) = rewritten("a.test.js", &old, "one", "two");
    assert!(message.contains("xtwo' (was: …x"), "{message}");
    assert!(message.len() < 200, "{message}");
}

#[test]
fn a_formatter_changes_no_expectation() {
    for (from, to) in [
        ("toBe('it\\'s')", "toBe(\"it's\")"),
        ("toEqual({ 'a': 1 })", "toEqual({ a: 1 })"),
        ("toBe(1000)", "toBe(1_000)"),
        (
            "toMatchInlineSnapshot(`\n  a\n    b\n`)",
            "toMatchInlineSnapshot(`\n    a\n      b\n  `)",
        ),
    ] {
        let (old, new) = (
            format!("expect(f(1)).{from};\n"),
            format!("expect(f(1)).{to};\n"),
        );
        assert!(found("a.test.ts", &old, &new).is_empty(), "{to}");
    }
    // Whitespace inside a string is part of the value, and the finding shows it.
    let (_, message) = rewritten("a.test.ts", "expect(f(1)).toBe('a  b');\n", "a  b", "a b");
    assert!(message.ends_with("'a b' (was: 'a  b')"), "{message}");
}

#[test]
fn an_assertion_moved_onto_the_place_of_another_is_no_finding() {
    let old = "expect(s()).toBe('b');\none();\ntwo();\npop();\nexpect(s()).toBe('a');\n";
    let new = "one();\ntwo();\npop();\nexpect(s()).toBe('b');\n";
    let found = found("a.test.ts", old, new);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["rule"], "removed-assertion");
}

#[test]
fn a_line_added_to_or_removed_from_an_expected_value_is_a_finding() {
    let short = "expect(f(1)).toEqual([\n  1,\n  3,\n]);\n";
    let long = "expect(f(1)).toEqual([\n  1,\n  2,\n  3,\n]);\n";
    for (old, new) in [(short, long), (long, short)] {
        let found = found("a.test.ts", old, new);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0]["rule"], "changed-expectation");
    }
}

#[test]
fn quotes_in_a_byte_string_do_not_hide_the_code_after_it() {
    let old = "#[test]\nfn a() {\n    send(b\"\\\"\");\n    assert_eq!(f(1), \"x\");\n}\n";
    assert_eq!(rewritten("tests/a.rs", old, "\"x\"", "\"y\"").0, 4);
    let old = "assert_eq!(f(1), b\"x\");\n";
    assert_eq!(rewritten("tests/a.rs", old, "\"x\"", "\"y\"").0, 1);
}
