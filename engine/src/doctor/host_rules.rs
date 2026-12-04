//! The shell-command rules a host's own settings hold, read from the text of its files: Claude
//! `Bash(…)` permission rules, Codex `prefix_rule` calls and Gemini CLI policy rules for
//! `run_shell_command`. Each becomes a `{pattern, outcome, probe}` where `outcome` is Craft's
//! `forbid`, `ask` or `allow` and `probe` is the literal command prefix the rule names, so the
//! caller can ask Craft's own policy about it; a rule without a literal prefix has none.

use serde_json::{Value, json};

fn rule(pattern: &str, outcome: &str, probe: Option<String>) -> Value {
    json!({"pattern": pattern, "outcome": outcome, "probe": probe})
}

/// The literal command words before the first wildcard, or `None` when nothing literal is left.
fn literal(prefix: &str) -> Option<String> {
    let words = prefix.split('*').next().unwrap_or_default();
    let words = words.strip_suffix(':').unwrap_or(words).trim();
    (!words.is_empty()).then(|| words.to_owned())
}

/// One Claude permission rule under `outcome` (`deny`, `ask` or `allow`): `Bash(git push:*)`,
/// `Bash(npm publish *)` or `Bash` for every command. Rules for other tools are `None`.
pub fn claude(entry: &str, outcome: &str) -> Option<Value> {
    let outcome = match outcome {
        "deny" => "forbid",
        "ask" => "ask",
        "allow" => "allow",
        _ => return None,
    };
    let entry = entry.trim();
    if entry == "Bash" {
        return Some(rule("every command", outcome, None));
    }
    let inner = entry.strip_prefix("Bash(")?.strip_suffix(')')?.trim();
    Some(rule(inner, outcome, literal(inner)))
}

/// The double-quoted or single-quoted strings in `text`, in order.
fn strings(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '"' && c != '\'' {
            continue;
        }
        let mut value = String::new();
        let mut escaped = false;
        for next in chars.by_ref() {
            match next {
                _ if escaped => {
                    value.push(next);
                    escaped = false;
                }
                '\\' => escaped = true,
                _ if next == c => break,
                _ => value.push(next),
            }
        }
        found.push(value);
    }
    found
}

/// `text` without `#` comments, leaving a `#` inside a string.
fn uncommented(text: &str) -> String {
    text.lines()
        .map(|line| {
            let mut quote: Option<char> = None;
            for (at, c) in line.char_indices() {
                match (quote, c) {
                    (None, '"' | '\'') => quote = Some(c),
                    (Some(open), _) if c == open => quote = None,
                    (None, '#') => return &line[..at],
                    _ => {}
                }
            }
            line
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text from an opening bracket at `start` to its match, quotes respected.
fn bracketed(text: &str, start: usize, open: char, close: char) -> Option<&str> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    for (at, c) in text[start..].char_indices() {
        match (quote, c) {
            (Some(q), _) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, _) if c == open => depth += 1,
            (None, _) if c == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[start + 1..start + at]);
                }
            }
            _ => {}
        }
    }
    None
}

/// The value after `name =` in a call's arguments: a list in brackets or one quoted string.
fn argument<'a>(arguments: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(found) = arguments[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        let before = arguments[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let rest = arguments[from..].trim_start();
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        let value = value.trim_start();
        let start = arguments.len() - value.len();
        return match value.chars().next()? {
            '[' => bracketed(arguments, start, '[', ']'),
            '"' | '\'' => {
                let quote = value.chars().next()?;
                let end = value[1..].find(quote)?;
                Some(&value[..end + 2])
            }
            _ => None,
        };
    }
    None
}

/// The `prefix_rule(…)` calls of a Codex `.rules` file. `pattern` words are literals or lists
/// of alternatives (`{view|list}`, probed with the first); `decision` is `allow` when absent,
/// `prompt` asks and `forbidden` forbids. A call whose pattern cannot be read is left out.
pub fn codex(text: &str) -> Vec<Value> {
    let text = uncommented(text);
    let mut rules = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find("prefix_rule") {
        let at = from + found + "prefix_rule".len();
        from = at;
        let Some(open) = text[at..].find('(').map(|o| at + o) else {
            break;
        };
        if !text[at..open].trim().is_empty() {
            continue;
        }
        let Some(arguments) = bracketed(&text, open, '(', ')') else {
            break;
        };
        from = open + arguments.len();
        let Some(pattern) = argument(arguments, "pattern") else {
            continue;
        };
        let mut words = Vec::new();
        let mut probe = Vec::new();
        let mut rest = pattern;
        while let Some(start) = rest.find(['"', '\'', '[']) {
            if rest[start..].starts_with('[') {
                let Some(choices) = bracketed(rest, start, '[', ']') else {
                    break;
                };
                let choices = strings(choices);
                probe.push(choices.first().cloned().unwrap_or_default());
                words.push(format!("{{{}}}", choices.join("|")));
                rest = &rest[start + choices_len(rest, start)..];
            } else {
                let Some(word) = strings(&rest[start..]).into_iter().next() else {
                    break;
                };
                let quote = rest[start..].chars().next().unwrap_or('"');
                let end = rest[start + 1..]
                    .find(quote)
                    .map_or(rest.len(), |e| start + e + 2);
                probe.push(word.clone());
                words.push(word);
                rest = &rest[end.min(rest.len())..];
            }
        }
        if words.is_empty() {
            continue;
        }
        let decision = argument(arguments, "decision")
            .and_then(|value| strings(value).into_iter().next())
            .unwrap_or_else(|| "allow".into());
        let outcome = match decision.as_str() {
            "forbidden" => "forbid",
            "prompt" => "ask",
            "allow" => "allow",
            _ => continue,
        };
        rules.push(rule(&words.join(" "), outcome, Some(probe.join(" "))));
    }
    rules
}

/// The length of the bracketed list starting at `start`, brackets included.
fn choices_len(text: &str, start: usize) -> usize {
    bracketed(text, start, '[', ']').map_or(text.len() - start, |inner| inner.len() + 2)
}

/// The `[[rule]]` tables of a Gemini CLI policy file that apply to `run_shell_command`:
/// `commandPrefix` (one or a list, each a rule), `commandRegex`, or neither for every command.
/// `deny` forbids, `ask_user` asks (and refuses outside an interactive session) and `allow`
/// allows; another decision leaves the rule out.
pub fn gemini(text: &str) -> Vec<Value> {
    let text = uncommented(text);
    let mut rules = Vec::new();
    for table in text.split("[[rule]]").skip(1) {
        let table = table.split("\n[").next().unwrap_or(table);
        let value = |key: &str| {
            table.lines().find_map(|line| {
                let (name, value) = line.split_once('=')?;
                (name.trim() == key).then(|| value.trim())
            })
        };
        let tools = value("toolName").map(strings).unwrap_or_default();
        if !tools.iter().any(|tool| tool == "run_shell_command") {
            continue;
        }
        let outcome = match value("decision")
            .map(strings)
            .unwrap_or_default()
            .first()
            .map(String::as_str)
        {
            Some("deny") => "forbid",
            Some("ask_user") => "ask",
            Some("allow") => "allow",
            _ => continue,
        };
        if let Some(prefixes) = value("commandPrefix") {
            for prefix in strings(prefixes) {
                rules.push(rule(&prefix, outcome, literal(&prefix)));
            }
        } else if let Some(regex) =
            value("commandRegex").and_then(|v| strings(v).into_iter().next())
        {
            rules.push(rule(&format!("/{regex}/"), outcome, None));
        } else {
            rules.push(rule("every command", outcome, None));
        }
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_bash_rules_keep_their_literal_prefix() {
        assert_eq!(
            claude("Bash(git push --force:*)", "deny"),
            Some(rule(
                "git push --force:*",
                "forbid",
                Some("git push --force".into())
            ))
        );
        assert_eq!(
            claude("Bash(npm publish *)", "ask").unwrap()["probe"],
            "npm publish"
        );
        assert_eq!(claude("Bash", "allow").unwrap()["probe"], Value::Null);
        assert_eq!(claude("Read(./.env)", "deny"), None);
        assert_eq!(claude("Bash(*)", "deny").unwrap()["probe"], Value::Null);
    }

    #[test]
    fn codex_prefix_rules_map_decisions_and_alternatives() {
        let text = r#"
# a comment with prefix_rule(pattern = ["no"])
prefix_rule(
    pattern = ["git", "push", "--force"],
    decision = "forbidden",
    justification = "history stays",
)
prefix_rule(pattern = ["gh", "pr", ["view", "list"]], decision = "prompt")
prefix_rule(pattern = ["ls"])
prefix_rule(decision = "prompt")
"#;
        let rules = codex(text);
        assert_eq!(rules.len(), 3, "{rules:?}");
        assert_eq!(
            rules[0],
            rule(
                "git push --force",
                "forbid",
                Some("git push --force".into())
            )
        );
        assert_eq!(rules[1]["pattern"], "gh pr {view|list}");
        assert_eq!(rules[1]["probe"], "gh pr view");
        assert_eq!(rules[1]["outcome"], "ask");
        assert_eq!(rules[2]["outcome"], "allow");
    }

    #[test]
    fn gemini_shell_rules_are_read_and_other_tools_left_out() {
        let text = r#"
[[rule]]
toolName = "run_shell_command"
commandPrefix = ["git push", "npm publish"]
decision = "ask_user"
priority = 100

[[rule]]
toolName = "write_file"
decision = "deny"

[[rule]]
toolName = "run_shell_command"
commandRegex = "rm -rf .*"
decision = "deny"
"#;
        let rules = gemini(text);
        assert_eq!(rules.len(), 3, "{rules:?}");
        assert_eq!(rules[0], rule("git push", "ask", Some("git push".into())));
        assert_eq!(rules[1]["probe"], "npm publish");
        assert_eq!(rules[2]["pattern"], "/rm -rf .*/");
        assert_eq!(rules[2]["outcome"], "forbid");
        assert_eq!(rules[2]["probe"], Value::Null);
    }
}
