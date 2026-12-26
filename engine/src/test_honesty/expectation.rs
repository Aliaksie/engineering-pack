//! An existing assertion whose expected value a change rewrote in place: the same assertion of
//! the same actual expression, in the same test, with another literal. Often a legitimate
//! change of behavior, so the finding states both values and judges neither.
//!
//! A formatter may split an assertion over lines, and then a hunk holds only the literal. So
//! the file before the change is rebuilt from the hunks, and assertions are read whole from
//! both texts.
//!
//! Which operand is the expected one: the matcher's argument in `expect(actual).toBe(literal)`
//! and `assertThat(actual).isEqualTo(literal)`. An equality assertion has two operands whose
//! order differs by library, and Rust's `assert_eq!(left, right)` names neither, so there the
//! expected operand is the only one of the two that is a literal. With two literals or none it
//! is unknown and nothing is reported. Arguments after the operands are the message.
use super::declares;
use crate::debt::{Hunk, excerpt};
use serde_json::{Value, json};
use std::ops::Range;

/// Equality assertions of two operands, by their last name in lower case.
const PAIRS: &[&str] = &[
    "assert_eq",
    "assert_ne",
    "assert_equal",
    "assert_not_equal",
    "assertequal",
    "assertequals",
    "assertnotequal",
    "assertnotequals",
    "assertalmostequal",
    "assertsame",
    "assertarrayequals",
    "assertiterableequals",
    "assertlistequal",
    "assertdictequal",
    "asserttupleequal",
    "assertsetequal",
    "assertcountequal",
    "equal",
    "equals",
    "notequal",
    "strictequal",
    "notstrictequal",
    "deepequal",
    "notdeepequal",
    "deepstrictequal",
    "notdeepstrictequal",
    "equalvalues",
    "areequal",
    "arenotequal",
];

/// Words a literal may hold: constants, and the wrappers that only build a value of literals.
const LITERAL_WORDS: &[&str] = &[
    "true",
    "false",
    "null",
    "undefined",
    "nil",
    "NaN",
    "Infinity",
    "True",
    "False",
    "None",
    "Some",
    "Ok",
    "Err",
    "vec",
    "json",
    "String",
    "from",
    "to_string",
    "to_owned",
    "into",
];

/// Operators read as one token, longest first.
const OPERATORS: &[&str] = &[
    "===", "!==", "==", "!=", "<=", ">=", "&&", "||", "=>", "->", "::",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Word,
    Number,
    /// A string, character or regular-expression literal.
    Text,
    /// A string that holds an expression.
    Template,
    Sign,
}

#[derive(Debug)]
struct Token {
    kind: Kind,
    raw: String,
    /// Whitespace or a comment stands before it.
    spaced: bool,
    first: usize,
    last: usize,
}

impl Token {
    fn is(&self, text: &str) -> bool {
        self.raw == text && matches!(self.kind, Kind::Word | Kind::Sign)
    }

    /// The token without what a formatter may change: `'it\'s'` and `"it's"` are one value, and
    /// so are `1000` and `1_000`.
    fn value(&self) -> String {
        match self.kind {
            Kind::Number => self.raw.replace('_', ""),
            Kind::Text if self.raw.len() > 1 && self.raw.starts_with(['\'', '"', '`']) => self.raw
                [1..self.raw.len() - 1]
                .replace("\\'", "'")
                .replace("\\\"", "\"")
                .replace("\\`", "`"),
            _ => self.raw.clone(),
        }
    }
}

/// What the lexer needs to know of a file's language, by its extension.
struct Language<'a>(&'a str);

impl Language<'_> {
    fn of(file: &str) -> Language<'_> {
        Language(file.rsplit_once('.').map_or("", |(_, extension)| extension))
    }

    fn script(&self) -> bool {
        matches!(
            self.0,
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx"
        )
    }

    fn hash_comments(&self) -> bool {
        matches!(self.0, "py" | "rb" | "php" | "ex" | "exs" | "sh")
    }

    fn slash_comments(&self) -> bool {
        !self.hash_comments() || self.0 == "php"
    }

    /// Whether an ordinary quoted string may run over several lines.
    fn long_strings(&self) -> bool {
        matches!(self.0, "rs" | "rb" | "php")
    }

    /// Whether a string's text holds an expression.
    fn interpolates(&self, raw: &str) -> bool {
        match self.0 {
            "rb" => raw.contains("#{"),
            "kt" | "php" => raw.starts_with('"') && raw.contains('$'),
            _ => self.script() && raw.starts_with('`') && raw.contains("${"),
        }
    }
}

fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn starts(chars: &[char], at: usize, text: &str) -> bool {
    text.chars()
        .enumerate()
        .all(|(offset, c)| chars.get(at + offset) == Some(&c))
}

/// The end of the quoted text that starts at `at` with a quote, or `None` when that quote
/// opens no string (a Rust lifetime, an apostrophe).
fn quoted(chars: &[char], at: usize, language: &Language) -> Option<usize> {
    let quote = chars[at];
    if language.0 == "rs" && quote == '\'' {
        let escaped = chars.get(at + 1) == Some(&'\\');
        return if escaped {
            (at + 3..(at + 13).min(chars.len()))
                .find(|&end| chars[end] == '\'')
                .map(|end| end + 1)
        } else {
            (chars.get(at + 2) == Some(&'\'')).then_some(at + 3)
        };
    }
    let triple: String = std::iter::repeat_n(quote, 3).collect();
    if quote != '`' && language.0 != "rs" && !language.script() && starts(chars, at, &triple) {
        let mut end = at + 3;
        while end < chars.len() {
            if starts(chars, end, &triple) {
                return Some(end + 3);
            }
            end += if chars[end] == '\\' { 2 } else { 1 };
        }
        return None;
    }
    let long = quote == '`' || language.long_strings();
    let mut end = at + 1;
    let mut depth = 0usize;
    while end < chars.len() {
        match chars[end] {
            '\n' if !long => return None,
            '\\' if !(quote == '`' && language.0 == "go") => end += 1,
            '{' if quote == '`' && (depth > 0 || chars[end - 1] == '$') => depth += 1,
            '}' if depth > 0 => depth -= 1,
            c if c == quote && depth == 0 => return Some(end + 1),
            _ => {}
        }
        end += 1;
    }
    None
}

/// The end of a string with a prefix that starts at `at`: Rust's `b"…"` and `c"…"`, Python's
/// `b'…'`, `r'…'` and `u'…'`. A Python `f'…'` holds expressions and is no literal.
fn prefixed(chars: &[char], at: usize, language: &Language) -> Option<usize> {
    let prefixes: &[&str] = match language.0 {
        "rs" => &["b", "c"],
        "py" => &["rb", "br", "Rb", "bR", "b", "r", "u", "B", "R", "U"],
        _ => return None,
    };
    prefixes.iter().find_map(|prefix| {
        let quote = at + prefix.len();
        (starts(chars, at, prefix) && matches!(chars.get(quote), Some('"' | '\'')))
            .then(|| quoted(chars, quote, language))
            .flatten()
    })
}

/// The end of a raw Rust string that starts at `at` with its `r` or `br`.
fn raw_string(chars: &[char], at: usize) -> Option<usize> {
    let mut open = at + usize::from(chars[at] == 'b');
    if chars.get(open) != Some(&'r') {
        return None;
    }
    open += 1;
    let hashes = chars.get(open..)?.iter().take_while(|c| **c == '#').count();
    open += hashes;
    if chars.get(open) != Some(&'"') {
        return None;
    }
    let close: String = std::iter::once('"')
        .chain(std::iter::repeat_n('#', hashes))
        .collect();
    (open + 1..chars.len())
        .find(|&end| starts(chars, end, &close))
        .map(|end| end + close.len())
}

/// The end of a regular expression that starts at `at` with `/`, on one line.
fn regex(chars: &[char], at: usize) -> Option<usize> {
    let mut class = false;
    let mut end = at + 1;
    while end < chars.len() && chars[end] != '\n' {
        match chars[end] {
            '\\' => end += 1,
            '[' => class = true,
            ']' => class = false,
            '/' if !class => {
                let flags = chars[end + 1..].iter().take_while(|c| word(**c)).count();
                return Some(end + 1 + flags);
            }
            _ => {}
        }
        end += 1;
    }
    None
}

/// The tokens of `text`, without its comments.
fn tokens(text: &str, language: &Language) -> Vec<Token> {
    let chars: Vec<char> = text.chars().collect();
    let mut found: Vec<Token> = Vec::new();
    let (mut at, mut line, mut spaced) = (0, 1, false);
    while at < chars.len() {
        let c = chars[at];
        if c.is_whitespace() {
            line += usize::from(c == '\n');
            spaced = true;
            at += 1;
            continue;
        }
        let line_comment = (language.hash_comments() && c == '#')
            || (language.slash_comments() && starts(&chars, at, "//"));
        if line_comment {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
            spaced = true;
            continue;
        }
        if language.slash_comments() && starts(&chars, at, "/*") {
            at += 2;
            while at < chars.len() && !starts(&chars, at, "*/") {
                line += usize::from(chars[at] == '\n');
                at += 1;
            }
            at += 2;
            spaced = true;
            continue;
        }
        // A regular expression stands where a value may start, a division after a value.
        let value_before = found.last().is_some_and(|token| {
            token.kind != Kind::Sign || matches!(token.raw.as_str(), ")" | "]" | "}")
        });
        let text_end = match c {
            '"' | '\'' | '`' => quoted(&chars, at, language),
            'r' | 'b' if language.0 == "rs" => {
                raw_string(&chars, at).or_else(|| prefixed(&chars, at, language))
            }
            _ if c.is_ascii_alphabetic() => prefixed(&chars, at, language),
            '/' if language.script() && !value_before => regex(&chars, at),
            _ => None,
        };
        let (kind, end) = if let Some(end) = text_end {
            (Kind::Text, end.min(chars.len()))
        } else if c.is_ascii_digit() {
            let mut end = at + 1;
            while end < chars.len()
                && (word(chars[end])
                    || (chars[end] == '.' && chars.get(end + 1).is_some_and(char::is_ascii_digit)))
            {
                end += 1;
            }
            (Kind::Number, end)
        } else if word(c) {
            let length = chars[at..].iter().take_while(|c| word(**c)).count();
            (Kind::Word, at + length)
        } else {
            let length = OPERATORS
                .iter()
                .find(|operator| starts(&chars, at, operator))
                .map_or(1, |operator| operator.len());
            (Kind::Sign, at + length)
        };
        let raw: String = chars[at..end].iter().collect();
        let kind = if kind == Kind::Text && language.interpolates(&raw) {
            Kind::Template
        } else {
            kind
        };
        let first = line;
        line += raw.matches('\n').count();
        found.push(Token {
            kind,
            raw,
            spaced,
            first,
            last: line,
        });
        spaced = false;
        at = end;
    }
    found
}

/// The index after the bracket that closes the one at `open`.
fn closed(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        if token.kind != Kind::Sign {
            continue;
        }
        match token.raw.as_str() {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
}

/// Where the signs of `wanted` stand in `range`, outside any bracket.
fn outside(tokens: &[Token], range: Range<usize>, wanted: &[&str]) -> Vec<usize> {
    let mut found = Vec::new();
    let mut at = range.start;
    while at < range.end {
        let token = &tokens[at];
        if token.is("(") || token.is("[") || token.is("{") {
            at = closed(tokens, at).unwrap_or(range.end);
            continue;
        }
        if wanted.iter().any(|sign| token.is(sign)) {
            found.push(at);
        }
        at += 1;
    }
    found
}

/// The arguments between the brackets at `open` and before `end`.
fn arguments(tokens: &[Token], open: usize, end: usize) -> Vec<Range<usize>> {
    let inner = open + 1..end - 1;
    let mut from = inner.start;
    let mut found = Vec::new();
    for comma in outside(tokens, inner.clone(), &[","]) {
        found.push(from..comma);
        from = comma + 1;
    }
    found.push(from..inner.end);
    found.retain(|range| !range.is_empty());
    found
}

/// Whether `range` is a value written out: literals, and collections and wrappers of them.
fn literal(tokens: &[Token], range: &Range<usize>) -> bool {
    !range.is_empty()
        && range.clone().all(|at| {
            let token = &tokens[at];
            match token.kind {
                Kind::Number | Kind::Text => true,
                Kind::Template => false,
                Kind::Word => {
                    LITERAL_WORDS.contains(&token.raw.as_str())
                        // A key of an object.
                        || (at + 1 < range.end && tokens[at + 1].is(":"))
                }
                Kind::Sign => matches!(
                    token.raw.as_str(),
                    "(" | ")"
                        | "["
                        | "]"
                        | "{"
                        | "}"
                        | ","
                        | ":"
                        | "."
                        | "-"
                        | "+"
                        | "&"
                        | "!"
                        | "::"
                        | "=>"
                ),
            }
        })
}

/// One assertion with a literal expected value.
#[derive(Debug)]
struct Assertion {
    /// Its lines.
    first: usize,
    last: usize,
    /// What makes it the same assertion: its name, its matcher or operator, which operand is
    /// expected, and its actual expression, whatever their layout.
    subject: String,
    /// The expected value, whatever its layout and quotes.
    value: String,
    actual: Range<usize>,
    expected: Range<usize>,
}

/// The one of two operands that is a literal, as `(expected, actual)`.
fn expected_of(
    tokens: &[Token],
    left: Range<usize>,
    right: Range<usize>,
) -> Option<(Range<usize>, Range<usize>, &'static str)> {
    match (literal(tokens, &left), literal(tokens, &right)) {
        (true, false) => Some((left, right, "left")),
        (false, true) => Some((right, left, "right")),
        _ => None,
    }
}

/// `left == right` as the whole of `range`.
fn comparison(
    tokens: &[Token],
    range: Range<usize>,
) -> Option<(String, Range<usize>, Range<usize>)> {
    let operators = outside(
        tokens,
        range.clone(),
        &["==", "===", "!=", "!==", "&&", "||", "and", "or", "?"],
    );
    let [operator] = operators[..] else {
        return None;
    };
    let sign = &tokens[operator].raw;
    if !sign.ends_with('=') {
        return None;
    }
    let (expected, actual, side) =
        expected_of(tokens, range.start..operator, operator + 1..range.end)?;
    Some((format!("assert {sign} {side}"), actual, expected))
}

/// The assertion whose name starts at `at`, if one does and its expected value is known.
fn assertion(tokens: &[Token], at: usize, language: &Language) -> Option<Assertion> {
    let joins = |token: &Token| token.is(".") || token.is("::") || token.is("->");
    if tokens[at].kind != Kind::Word || (at > 0 && joins(&tokens[at - 1])) {
        return None;
    }
    let built =
        |form: String, actual: Range<usize>, expected: Range<usize>, end: usize| Assertion {
            first: tokens[at].first,
            last: tokens[end - 1].last,
            subject: format!("{form}\u{1f}{}", canonical(tokens, &actual)),
            value: canonical(tokens, &expected),
            actual,
            expected,
        };
    if language.0 == "py" && tokens[at].is("assert") {
        // To the end of the statement: a line end outside brackets, or its message.
        let mut end = at + 1;
        while end < tokens.len() && tokens[end].first == tokens[end - 1].last {
            end = match tokens[end].raw.as_str() {
                "(" | "[" | "{" => closed(tokens, end)?,
                _ => end + 1,
            };
        }
        let stop = outside(tokens, at + 1..end, &[","])
            .first()
            .copied()
            .unwrap_or(end);
        let (form, actual, expected) = comparison(tokens, at + 1..stop)?;
        return Some(built(form, actual, expected, end));
    }
    // The called path: `assert.equal`, `assert_eq!`, `$this->assertSame`.
    let mut path = vec![tokens[at].raw.as_str()];
    let mut open = at + 1;
    while open + 1 < tokens.len() && joins(&tokens[open]) && tokens[open + 1].kind == Kind::Word {
        path.push(&tokens[open + 1].raw);
        open += 2;
    }
    if tokens.get(open).is_some_and(|token| token.is("!")) {
        open += 1;
    }
    if !tokens.get(open)?.is("(") {
        return None;
    }
    let name = *path.last()?;
    let end_of = closed(tokens, open)?;
    let given = arguments(tokens, open, end_of);
    if path[0] == "expect" || name == "assertThat" {
        let (matcher, expected, end) = matched(tokens, end_of)?;
        let form = format!("{} {}", path.join("."), canonical(tokens, &matcher));
        let mut found = built(form, given.first()?.clone(), expected, end);
        // Jest ignores how far a snapshot in the test is indented.
        if tokens[matcher]
            .iter()
            .any(|t| t.raw.ends_with("InlineSnapshot"))
        {
            found.value = unindented(&found.value);
        }
        return Some(found);
    }
    if path == ["assert"] {
        let (form, actual, expected) = comparison(tokens, given.first()?.clone())?;
        return Some(built(form, actual, expected, end_of));
    }
    let lower = name.to_lowercase();
    let asserts = lower.starts_with("assert")
        || path
            .iter()
            .any(|part| matches!(*part, "assert" | "Assert" | "require"));
    if !asserts || !PAIRS.contains(&lower.as_str()) {
        return None;
    }
    // Testify takes the test first.
    let given = &given[usize::from(language.0 == "go").min(given.len())..];
    let [left, right, rest @ ..] = given else {
        return None;
    };
    // `(message, expected, actual)` in JUnit 4, `(expected, actual, message)` in JUnit 5.
    let (mut left, mut right) = (left, right);
    if let ([last], "java" | "kt" | "groovy") = (rest, language.0)
        && left.len() == 1
        && tokens[left.start].kind == Kind::Text
        && !literal(tokens, last)
        && !last.clone().any(|at| tokens[at].is("->"))
    {
        (left, right) = (right, last);
    }
    let (expected, actual, side) = expected_of(tokens, left.clone(), right.clone())?;
    let form = format!("{} {side}", path.join("."));
    Some(built(form, actual, expected, end_of))
}

/// `.matcher(expected)` from `from`, the end of `expect(…)`: the chain up to the last call's
/// arguments, the expected value, and the end of the assertion.
fn matched(tokens: &[Token], from: usize) -> Option<(Range<usize>, Range<usize>, usize)> {
    let mut at = from;
    let mut last = None;
    let mut worded = false;
    while at < tokens.len() {
        // A member, or RSpec's `to eq(…)`.
        let member = tokens[at].is(".");
        let follows = ["to", "not_to", "to_not"]
            .iter()
            .any(|word| tokens[at - 1].is(word));
        let name = at + usize::from(member);
        if !(member || follows) || tokens.get(name).is_none_or(|t| t.kind != Kind::Word) {
            break;
        }
        worded |= tokens[name].is("to");
        at = name + 1;
        if tokens.get(at).is_some_and(|token| token.is("(")) {
            let end = closed(tokens, at)?;
            last = Some((at, end));
            at = end;
        }
    }
    let (open, end) = last?;
    // Chai takes a message after the expected value.
    let given = arguments(tokens, open, end);
    let expected = if worded {
        given.first()?.clone()
    } else {
        given.first()?.start..given.last()?.end
    };
    literal(tokens, &expected).then_some((from..open, expected, end))
}

/// `text` without the indentation its lines after the first share.
fn unindented(text: &str) -> String {
    let indent = |line: &str| line.len() - line.trim_start_matches([' ', '\t']).len();
    let shared = text
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .map(indent)
        .min()
        .unwrap_or(0);
    text.split('\n')
        .enumerate()
        .map(|(at, line)| match at {
            0 => line,
            _ if line.trim().is_empty() => "",
            _ => &line[shared..],
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `range` without its layout, its quote style and a comma that only precedes a closing
/// bracket, so equal code gives equal text.
fn canonical(tokens: &[Token], range: &Range<usize>) -> String {
    let mut text = String::new();
    for at in range.clone() {
        let closes = |token: &Token| token.is(")") || token.is("]") || token.is("}");
        if tokens[at].is(",") && tokens.get(at + 1).is_some_and(closes) {
            continue;
        }
        // A string is not the same as a word or number that spells it, except as a key.
        let key = tokens.get(at + 1).is_some_and(|next| next.is(":"));
        text.push(if tokens[at].kind == Kind::Text && !key {
            '\u{1e}'
        } else {
            '\u{1f}'
        });
        text.push_str(&tokens[at].value());
    }
    text
}

/// `range` as written, on one line; a line end inside a string shows as `\n`.
fn written(tokens: &[Token], range: &Range<usize>) -> String {
    let mut text = String::new();
    for at in range.clone() {
        if tokens[at].spaced && at > range.start {
            text.push(' ');
        }
        text.push_str(&tokens[at].raw.replace('\r', "").replace('\n', "\\n"));
    }
    text
}

/// A declared test: its name, the group it is in, and the line that holds its name.
struct Declared {
    name: String,
    group: String,
    line: usize,
}

/// One version of the file: its tokens, tests and assertions.
struct Side {
    tokens: Vec<Token>,
    tests: Vec<Declared>,
    assertions: Vec<Assertion>,
}

impl Side {
    fn read(lines: Vec<&str>, language: &Language) -> Side {
        let tokens = tokens(&lines.join("\n"), language);
        let assertions = (0..tokens.len())
            .filter_map(|at| assertion(&tokens, at, language))
            .collect();
        let mut tests: Vec<Declared> = Vec::new();
        let mut group = String::new();
        for (index, text) in lines.iter().enumerate() {
            if GROUPS
                .iter()
                .any(|start| text.trim_start().starts_with(start))
            {
                group = title(&lines, index);
            }
            if !declares(text) {
                continue;
            }
            // The name is on the line after the attributes.
            let Some(offset) = lines[index..]
                .iter()
                .position(|line| !line.trim_start().starts_with(['#', '@', '[']))
            else {
                continue;
            };
            let line = index + offset + 1;
            if tests.last().is_some_and(|test| test.line == line) {
                continue;
            }
            tests.push(Declared {
                name: title(&lines, line - 1),
                group: group.clone(),
                line,
            });
        }
        Side {
            tokens,
            tests,
            assertions,
        }
    }

    /// The test `assertion` is in: the last one declared before it.
    fn test(&self, assertion: &Assertion) -> Option<&Declared> {
        self.tests
            .iter()
            .rev()
            .find(|test| test.line <= assertion.first)
    }
}

/// How a line starts that opens a group of tests.
const GROUPS: &[&str] = &["describe", "context(", "suite(", "class "];

/// The name declared on line `at`: its title, which a formatter may put on the next line, or
/// the whole line in a language that names a function.
fn title(lines: &[&str], at: usize) -> String {
    let line = lines[at].trim();
    let titled = |line: &str| {
        let open = line.find(['\'', '"', '`'])?;
        let quote = line[open..].chars().next()?;
        line[open + 1..].split(quote).next().map(str::to_owned)
    };
    titled(line)
        .or_else(|| {
            line.ends_with('(')
                .then(|| titled(lines.get(at + 1)?))
                .flatten()
        })
        .unwrap_or_else(|| line.to_owned())
}

/// Whether two assertions are in one test. A test whose name only follows the rewritten value
/// (`gives 1h 00m` to `gives 1h 0m`) is still that test; one with another name only when
/// [`renamed`] finds evidence for it.
fn one_test(old: &Side, was: &Assertion, new: &Side, is: &Assertion) -> bool {
    match (old.test(was), new.test(is)) {
        (None, None) => true,
        (Some(earlier), Some(later)) => {
            let bare = |side: &Side, found: &Assertion| match &side.tokens[found.expected.clone()] {
                [token] => token.value(),
                _ => String::new(),
            };
            let (from, to) = (bare(old, was), bare(new, is));
            earlier.group == later.group
                && (earlier.name == later.name
                    || (!from.is_empty() && earlier.name.replace(&from, &to) == later.name)
                    || renamed(old, earlier, new, later, is))
        }
        _ => false,
    }
}

/// Whether `later` is `earlier` under another name: one name went and the other came, and either
/// another assertion of the test stayed as it was, or the rewritten one calls something with a
/// literal argument, so it asks the same question whatever the test is called.
fn renamed(
    old: &Side,
    earlier: &Declared,
    new: &Side,
    later: &Declared,
    rewritten: &Assertion,
) -> bool {
    let has = |side: &Side, test: &Declared| {
        side.tests
            .iter()
            .any(|other| other.group == test.group && other.name == test.name)
    };
    if has(new, earlier) || has(old, later) {
        return false;
    }
    let of = |side: &Side, test: &Declared| -> Vec<(String, String)> {
        side.assertions
            .iter()
            .filter(|found| side.test(found).is_some_and(|own| own.line == test.line))
            .map(|found| (found.subject.clone(), found.value.clone()))
            .collect()
    };
    let before = of(old, earlier);
    let asks = |at: usize| {
        at > 0
            && new.tokens[at].is("(")
            && new.tokens[at - 1].kind == Kind::Word
            && closed(&new.tokens, at).is_some_and(|end| {
                arguments(&new.tokens, at, end)
                    .iter()
                    .any(|argument| literal(&new.tokens, argument))
            })
    };
    of(new, later).iter().any(|kept| before.contains(kept)) || rewritten.actual.clone().any(asks)
}

/// The file before the change, with each hunk's first line there. `None` when `content` is not
/// the text the hunks lead to.
fn earlier<'a>(content: &[&'a str], hunks: &'a [Hunk]) -> Option<(Vec<&'a str>, Vec<usize>)> {
    let mut lines: Vec<&str> = Vec::new();
    let mut at = Vec::new();
    let mut next = 0;
    for hunk in hunks {
        let kept = if hunk.added.is_empty() {
            hunk.at
        } else {
            hunk.at.checked_sub(1)?
        };
        lines.extend(content.get(next..kept)?);
        at.push(lines.len() + 1);
        lines.extend(hunk.removed.iter().map(String::as_str));
        next = kept + hunk.added.len();
        let added = content.get(kept..next)?;
        if !added.iter().zip(&hunk.added).all(|(l, (_, r))| l == r) {
            return None;
        }
    }
    lines.extend(content.get(next..)?);
    Some((lines, at))
}

/// Both values, each cut near where they start to differ when either is long.
fn values(old: &str, new: &str) -> (String, String) {
    const SHOWN: usize = 80;
    if old.chars().count().max(new.chars().count()) <= SHOWN {
        return (old.to_owned(), new.to_owned());
    }
    let common = old.chars().zip(new.chars()).take_while(|(l, r)| l == r);
    let skipped = common.count().saturating_sub(20);
    let cut = |text: &str| {
        let rest: String = text.chars().skip(skipped).collect();
        format!("{}{}", if skipped > 0 { "…" } else { "" }, excerpt(&rest))
    };
    (cut(old), cut(new))
}

/// The assertions in `file` whose expected literal the change rewrote. `start` is the first
/// line of test code in `content`, the file after `hunks`.
pub(super) fn findings(file: &str, content: &str, start: usize, hunks: &[Hunk]) -> Vec<Value> {
    let within = |hunk: &Hunk| hunk.at >= start;
    if !hunks.iter().any(within) {
        return Vec::new();
    }
    let content: Vec<&str> = content.lines().collect();
    let Some((before, places)) = earlier(&content, hunks) else {
        return Vec::new();
    };
    if before.is_empty() {
        return Vec::new();
    }
    let language = Language::of(file);
    let old = Side::read(before, &language);
    let new = Side::read(content, &language);
    // The assertions each hunk touches, as indexes into both sides. A hunk that only adds or
    // only removes lines touches, on its empty side, the assertion it is inside of.
    let touched = |side: &Side, first: usize, count: usize| -> Vec<usize> {
        (0..side.assertions.len())
            .filter(|&at| {
                let found = &side.assertions[at];
                found.first < first + count && found.last >= first
            })
            .collect()
    };
    let pairs: Vec<(Vec<usize>, Vec<usize>)> = hunks
        .iter()
        .zip(&places)
        .filter(|(hunk, _)| within(hunk))
        .map(|(hunk, &place)| {
            (
                touched(&old, place, hunk.removed.len()),
                touched(
                    &new,
                    hunk.at + usize::from(hunk.added.is_empty()),
                    hunk.added.len(),
                ),
            )
        })
        .collect();
    let same_subject = |was: usize, is: usize| {
        let (was, is) = (&old.assertions[was], &new.assertions[is]);
        was.subject == is.subject && one_test(&old, was, &new, is)
    };
    let same_value = |was: usize, is: usize| old.assertions[was].value == new.assertions[is].value;
    let mut settled_old = vec![false; old.assertions.len()];
    let mut settled_new = vec![false; new.assertions.len()];
    // An assertion the change only moved, reformatted or gave another message comes first, so
    // no other one is taken for it.
    for &is in pairs.iter().flat_map(|(_, is)| is) {
        let moved = pairs
            .iter()
            .flat_map(|(was, _)| was)
            .find(|&&was| !settled_old[was] && same_value(was, is) && same_subject(was, is));
        if let Some(&was) = moved.filter(|_| !settled_new[is]) {
            settled_old[was] = true;
            settled_new[is] = true;
        }
    }
    let mut found = Vec::new();
    for (was, is) in &pairs {
        for &is in is {
            if settled_new[is] {
                continue;
            }
            let Some(&was) = was
                .iter()
                .find(|&&was| !settled_old[was] && same_subject(was, is))
            else {
                continue;
            };
            settled_old[was] = true;
            settled_new[is] = true;
            let assertion = &new.assertions[is];
            let (from, to) = values(
                &written(&old.tokens, &old.assertions[was].expected),
                &written(&new.tokens, &assertion.expected),
            );
            found.push(json!({
                "rule": "changed-expectation",
                "line": new.tokens[assertion.expected.start].first,
                "message": format!(
                    "changes the value a test expects of {}: {to} (was: {from})",
                    excerpt(&written(&new.tokens, &assertion.actual)),
                ),
            }));
        }
    }
    found
}

#[cfg(test)]
mod tests;
