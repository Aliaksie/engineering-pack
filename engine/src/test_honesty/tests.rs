use super::*;
use crate::debt::hunks;

fn rules(found: &[Value]) -> Vec<&str> {
    found.iter().map(|f| f["rule"].as_str().unwrap()).collect()
}

/// The hunks of a `-U0` diff built from `(old start, removed, new start, added)`.
fn diff(parts: &[(usize, &[&str], usize, &[&str])]) -> Vec<Hunk> {
    let mut text = String::from("--- a/f\n+++ b/f\n");
    for (old, removed, new, added) in parts {
        text.push_str(&format!(
            "@@ -{old},{} +{new},{} @@\n",
            removed.len(),
            added.len()
        ));
        for line in *removed {
            text.push_str(&format!("-{line}\n"));
        }
        for line in *added {
            text.push_str(&format!("+{line}\n"));
        }
    }
    hunks(&text)
}

#[test]
fn an_added_skip_or_focus_marker_is_a_finding_with_its_line() {
    let hunks = diff(&[(
        4,
        &["  it('adds', () => {"],
        4,
        &["  it.skip('adds', () => {", "  fit('subtracts', () => {"],
    )]);
    let found = findings("src/math.test.ts", "", &hunks);
    assert_eq!(rules(&found), vec!["skipped-test", "skipped-test"]);
    assert_eq!(found[0]["line"], 4);
    assert!(
        found[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("skips a test with it.skip(")
    );
    assert!(
        found[1]["message"]
            .as_str()
            .unwrap()
            .contains("the others stop running")
    );
}

#[test]
fn ordinary_code_that_spells_a_marker_is_no_finding() {
    let hunks = diff(&[(
        1,
        &[],
        1,
        &[
            "  process.exit(1);",
            "  const unit = profit(2);",
            "  // it.skip('was flaky')",
            "  log(\"it.skip( is a marker\");",
            "  let rest = items.iter().skip(1);",
        ],
    )]);
    assert!(findings("tests/cli.test.js", "", &hunks).is_empty());
}

#[test]
fn a_moved_skip_or_test_is_no_finding() {
    let hunks = diff(&[
        (3, &["#[ignore]", "#[test]", "fn slow() {}"], 2, &[]),
        (20, &[], 18, &["#[ignore]", "#[test]", "fn slow() {}"]),
    ]);
    assert!(findings("tests/cli.rs", "", &hunks).is_empty());
}

#[test]
fn removing_a_test_names_it_and_not_its_assertions() {
    let hunks = diff(&[(
        10,
        &[
            "#[test]",
            "fn parses_empty() {",
            "    assert_eq!(parse(\"\"), None);",
            "}",
        ],
        9,
        &[],
    )]);
    let found = findings("tests/parse.rs", "", &hunks);
    assert_eq!(rules(&found), vec!["removed-test"]);
    assert_eq!(found[0]["line"], 9);
    assert_eq!(
        found[0]["message"],
        "removes 1 test(s): fn parses_empty() {"
    );
}

#[test]
fn a_removed_or_commented_out_assertion_is_a_finding() {
    let hunks = diff(&[
        (
            5,
            &["    expect(total).toBe(3);"],
            5,
            &["    // expect(total).toBe(3);"],
        ),
        (
            9,
            &["    assert_eq!(rest, 2);", "    assert!(done);"],
            8,
            &[],
        ),
    ]);
    let found = findings("src/sum.spec.ts", "", &hunks);
    assert_eq!(
        rules(&found),
        vec!["loosened-assertion", "removed-assertion"]
    );
    assert_eq!(found[0]["line"], 5);
    assert!(
        found[0]["message"]
            .as_str()
            .unwrap()
            .starts_with("comments out an assertion")
    );
    assert_eq!(found[1]["line"], 8);
    assert_eq!(
        found[1]["message"],
        "removes 2 assertion(s): assert_eq!(rest, 2);"
    );
}

#[test]
fn an_exact_assertion_replaced_by_a_weaker_one_is_loosened() {
    let hunks = diff(&[(
        7,
        &[
            "    assert_eq!(items.len(), 3);",
            "    expect(user.name).toEqual('Ann');",
        ],
        7,
        &[
            "    assert!(items.len() > 0);",
            "    expect(user.name).toBeDefined();",
        ],
    )]);
    let found = findings("tests/users.rs", "", &hunks);
    assert_eq!(
        rules(&found),
        vec!["loosened-assertion", "loosened-assertion"]
    );
    assert_eq!(found[0]["line"], 7);
    assert_eq!(
        found[0]["message"],
        "replaces an exact assertion with a weaker one: assert!(items.len() > 0); (was: assert_eq!(items.len(), 3);)"
    );
}

#[test]
fn an_assertion_rewritten_as_strictly_is_no_finding() {
    let hunks = diff(&[(
        7,
        &["    assert_eq!(items.len(), 3);", "    assert!(ready);"],
        7,
        &[
            "    assert_eq!(items.len(), count);",
            "    assert!(ready && valid);",
        ],
    )]);
    assert!(findings("tests/users.rs", "", &hunks).is_empty());
}

#[test]
fn only_test_code_is_read() {
    let hunks = diff(&[(3, &["    assert!(index < len);"], 3, &[])]);
    // A production file: a runtime assertion removed is a refactor, not a weakened test.
    assert!(findings("src/buffer.rs", "fn f() {}\n", &hunks).is_empty());
    assert!(findings("src/buffer.py", "", &hunks).is_empty());
    // A Rust file's inline tests, after `#[cfg(test)]`.
    let content = "fn f() {}\n\n#[cfg(test)]\nmod tests {\n}\n";
    let above = diff(&[(2, &["    assert!(index < len);"], 2, &[])]);
    assert!(findings("src/buffer.rs", content, &above).is_empty());
    let below = diff(&[(5, &["    assert!(index < len);"], 4, &[])]);
    assert_eq!(
        rules(&findings("src/buffer.rs", content, &below)),
        vec!["removed-assertion"]
    );
}

#[test]
fn a_deleted_test_file_counts_its_tests() {
    let earlier = "import { it } from 'vitest';\nit('a', () => {});\ntest('b', () => {});\n";
    let found = deleted("src/a.test.ts", earlier).unwrap();
    assert_eq!(found["rule"], "deleted-test-file");
    assert_eq!(found["message"], "deletes a test file with 2 test(s)");
    // A fixture or a file that is no test.
    assert!(deleted("tests/fixtures/data.json", "{}").is_none());
    assert!(deleted("src/a.ts", earlier).is_none());
}

#[test]
fn test_declarations_across_runners() {
    for line in [
        "#[test]",
        "#[tokio::test(flavor = \"multi_thread\")]",
        "def test_parse():",
        "  @Test",
        "@Test(expected = Foo.class)",
        "[Fact]",
        "func TestParse(t *testing.T) {",
        "it \"parses\" do",
        "test.each([1, 2])('n %i', (n) => {",
    ] {
        assert!(declares(line), "{line}");
    }
    for line in [
        "@TestInstance(PER_CLASS)",
        "fn test_helper() {",
        "describe('x', () => {",
    ] {
        assert!(!declares(line), "{line}");
    }
}
