use super::*;

fn words(command: &str) -> Vec<Vec<String>> {
    bash(&command.chars().collect::<Vec<_>>())
}

/// Each command's words as `bash -c 'eval "set -- $1"'` gives them (GNU bash 3.2; the `\u`
/// row from the Bash 4.2+ manual), so the reader removes quotes as Bash does.
#[test]
fn quote_removal_gives_the_words_bash_runs() {
    let cases: &[(&str, &[&str])] = &[
        ("\\rm -rf /etc/foo", &["rm", "-rf", "/etc/foo"]),
        ("r\\m -rf /etc/foo", &["rm", "-rf", "/etc/foo"]),
        ("$'rm' -rf /etc/foo", &["rm", "-rf", "/etc/foo"]),
        ("r\"\"m -rf x", &["rm", "-rf", "x"]),
        ("cat .e\\nv", &["cat", ".env"]),
        ("cat $'.env'", &["cat", ".env"]),
        ("cat $'\\x2eenv'", &["cat", ".env"]),
        ("cat $'\\056env'", &["cat", ".env"]),
        ("cat $'\\u002eenv'", &["cat", ".env"]),
        ("g\\h pr create", &["gh", "pr", "create"]),
        ("$'g\\x68' pr create", &["gh", "pr", "create"]),
        ("\"g\"'h' pr create", &["gh", "pr", "create"]),
        ("$\"gh\" pr create", &["gh", "pr", "create"]),
        ("echo \"a\\\"b\"", &["echo", "a\"b"]),
        ("echo \"a\\\\b\"", &["echo", "a\\b"]),
        ("echo \"a\\$b\"", &["echo", "a$b"]),
        ("echo \"a\\qb\"", &["echo", "a\\qb"]),
        ("echo 'a\\\"b'", &["echo", "a\\\"b"]),
        ("echo $'a\\'b'", &["echo", "a'b"]),
        ("echo $'a\\0b'c", &["echo", "ac"]),
        ("echo $'\\c@x'", &["echo", ""]),
        ("echo $'\\q'", &["echo", "\\q"]),
        ("echo $'\\x'", &["echo", "\\x"]),
        ("echo $'\\xZ'", &["echo", "\\xZ"]),
        ("echo a\\ b", &["echo", "a b"]),
        ("echo \"\" ''", &["echo", "", ""]),
        ("echo $'\\t'", &["echo", "\t"]),
        ("echo a\\\nb", &["echo", "ab"]),
        ("echo \"a\\\nb\"", &["echo", "ab"]),
        ("echo $'\\101\\102'", &["echo", "AB"]),
    ];
    for (command, expected) in cases {
        assert_eq!(words(command), [expected.to_vec()], "{command:?}");
    }
}

/// Separators split commands only outside quotes and escapes; an escaped double quote does
/// not close its string, so the command after the string is still seen.
#[test]
fn separators_count_only_where_bash_reads_them() {
    assert_eq!(
        words("echo \"\\\"\" ; rm -rf /etc/foo"),
        [vec!["echo", "\""], vec!["rm", "-rf", "/etc/foo"]]
    );
    assert_eq!(
        words("echo \"a\\\"b\" && gh pr create --fill"),
        [vec!["echo", "a\"b"], vec!["gh", "pr", "create", "--fill"]]
    );
    assert_eq!(words("echo a\\;b"), [vec!["echo", "a;b"]]);
    assert_eq!(words("echo 'a;b' | wc"), [vec!["echo", "a;b"], vec!["wc"]]);
    assert_eq!(
        words("a\\\n; b"),
        [vec!["a"], vec!["b"]],
        "a joined line ends at the separator"
    );
}

/// Text that ends inside a quote or an escape keeps what it holds, so a command hidden
/// behind it is still read as words rather than dropped.
#[test]
fn unterminated_text_runs_to_the_end() {
    for (command, expected) in [
        ("rm 'a b", vec!["rm", "a b"]),
        ("rm \"a b", vec!["rm", "a b"]),
        ("rm $'a\\x41", vec!["rm", "aA"]),
        ("rm a\\", vec!["rm", "a\\"]),
        ("rm $'\\", vec!["rm", "\\"]),
        ("rm $'\\c", vec!["rm", "\\c"]),
        ("rm \"a\\", vec!["rm", "a\\"]),
    ] {
        assert_eq!(words(command), [expected], "{command:?}");
    }
}

struct Cases(u64);
impl Cases {
    fn next(&mut self, below: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % below as u64) as usize
    }
    fn text(&mut self, alphabet: &[char], longest: usize) -> Vec<char> {
        let length = self.next(longest + 1);
        (0..length)
            .map(|_| alphabet[self.next(alphabet.len())])
            .collect()
    }
}

#[test]
fn text_without_escapes_reads_the_same_both_ways() {
    let mut cases = Cases(0x1234_5678_9abc_def1);
    let alphabet = [
        'a', 'b', ' ', '\t', '\'', '"', ';', '|', '&', '\n', '$', '(', ')',
    ];
    for _ in 0..30_000 {
        let command = cases.text(&alphabet, 14);
        let text: String = command.iter().collect();
        if text.contains("$'") || text.contains("$\"") {
            continue;
        }
        assert_eq!(bash(&command), as_written(&command), "{text:?}");
    }
}

/// Malformed input never panics, and a long run never hangs: every escape, quote and separator in
/// arbitrary order, and a long run of each.
#[test]
fn malformed_and_long_input_is_read_without_failing() {
    let mut cases = Cases(0x0bad_cafe_dead_beef);
    let alphabet = [
        '\\', '\'', '"', '$', 'x', 'u', 'U', 'c', '0', '7', '9', 'f', ';', ' ', '\n', '@',
    ];
    for _ in 0..50_000 {
        let command = cases.text(&alphabet, 16);
        let _ = segments(&command);
    }
    for unit in [
        "\\",
        "$'\\x",
        "\"\\",
        "'",
        "$'\\U0010FFFF",
        "\\\n",
        "$'\\777",
    ] {
        let long: Vec<char> = unit.repeat(100_000).chars().collect();
        let _ = segments(&long);
    }
}

/// Both readings reach a decision: a Windows drive path keeps its backslashes as PowerShell
/// reads it, and an escaped command name is still seen as the command Bash runs.
#[test]
fn a_command_read_differently_by_bash_yields_both_readings() {
    let both = |command: &str| segments(&command.chars().collect::<Vec<_>>());
    assert_eq!(
        both("rm -rf C:\\Users\\me build\\out"),
        [
            vec!["rm", "-rf", "C:\\Users\\me", "build\\out"],
            vec!["rm", "-rf", "C:\\Users\\me", "buildout"]
        ],
        "a drive path keeps its backslashes in both readings"
    );
    assert_eq!(
        both("\\rm -rf /etc/foo"),
        [
            vec!["\\rm", "-rf", "/etc/foo"],
            vec!["rm", "-rf", "/etc/foo"]
        ]
    );
    assert_eq!(
        both("git status && git push"),
        [vec!["git", "status"], vec!["git", "push"]],
        "a command both shells read alike is read once"
    );
}
