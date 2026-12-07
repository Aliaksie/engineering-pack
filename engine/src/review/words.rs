//! The words of each simple command in a shell command line, read two ways so a policy
//! sees the command whichever shell runs it.
//!
//! As written, quotes group words and backslashes are kept: how PowerShell and `cmd` read a
//! path such as `C:\Users\me`. With Bash quote removal, a backslash escapes the next
//! character and `$'…'` decodes its escapes: `\rm`, `r\m`, `"rm"` and `$'rm'` are all `rm`.
//! A command whose two readings differ yields both, and a decision over its words takes the
//! strictest.
//!
//! What is read: the separators `;`, `|`, `&`, `)`, a `(` that starts a word and line ends
//! outside quotes; the
//! reserved words that open a compound command (`if`, `then`, `do`, `{`, `!` and their kin)
//! before a command's own words; backslash escapes, single and double quotes, `$'…'` with
//! its escapes and `$"…"`. What is not:
//! variable and parameter expansion, globbing, brace expansion, aliases and functions,
//! which need the shell's state; a word holding them is passed on as written. An
//! unterminated quote or a trailing backslash runs to the end of the text rather than
//! dropping it. Substitutions, here-documents and shell scripts are found by the caller.
use crate::values::js_space;

/// Words of each command segment, as written and then, where Bash would read them
/// differently, with Bash quote removal. Quotes group words and may be empty.
pub(super) fn segments(command: &[char]) -> Vec<Vec<String>> {
    let mut segments = as_written(command);
    for segment in bash(command) {
        if !segments.contains(&segment) {
            segments.push(segment);
        }
    }
    segments
}

/// Words with quotes removed and backslashes kept, as PowerShell and `cmd` read a path.
/// Unterminated quotes run to the end.
fn as_written(command: &[char]) -> Vec<Vec<String>> {
    let mut reader = Reader::default();
    let mut quote = None;
    for &character in command {
        if let Some(open) = quote {
            if character == open {
                quote = None;
            } else {
                reader.push(character);
            }
            continue;
        }
        match character {
            '\'' | '"' => {
                quote = Some(character);
                reader.started = true;
            }
            '(' if reader.started => reader.push('('),
            ';' | '|' | '&' | '(' | ')' | '\n' | '\r' => reader.end_segment(),
            space if js_space(space) => reader.end_word(),
            other => reader.push(other),
        }
    }
    reader.end_segment();
    reader.segments
}

/// Words after Bash quote removal.
fn bash(command: &[char]) -> Vec<Vec<String>> {
    let mut reader = Reader::default();
    let mut at = 0;
    while let Some(&character) = command.get(at) {
        at = match character {
            '\\' if reader.windows_path => {
                reader.push('\\');
                at + 1
            }
            '\\' => reader.escape(command, at),
            '\'' => reader.single(command, at + 1),
            '"' => reader.double(command, at + 1),
            '$' if command.get(at + 1) == Some(&'\'') => reader.ansi_c(command, at + 2),
            '$' if command.get(at + 1) == Some(&'"') => reader.double(command, at + 2),
            '(' if reader.started => {
                reader.push('(');
                at + 1
            }
            ';' | '|' | '&' | '(' | ')' | '\n' | '\r' => {
                reader.end_segment();
                at + 1
            }
            space if js_space(space) => {
                reader.end_word();
                at + 1
            }
            other => {
                if !reader.started {
                    reader.windows_path = windows_path(&command[at..]);
                }
                reader.push(other);
                at + 1
            }
        };
    }
    reader.end_segment();
    reader.segments
}

/// Whether a word starts as a Windows drive path, `C:\`: its backslashes separate folders in
/// both readings, since no Bash user escapes a drive letter's path. A network path is outside
/// any project in either reading.
fn windows_path(word: &[char]) -> bool {
    match word {
        [drive, ':', '\\', ..] => drive.is_ascii_alphabetic(),
        _ => false,
    }
}

/// Shell reserved words that can stand before a command's own words.
const RESERVED: [&str; 12] = [
    "if", "then", "elif", "else", "fi", "do", "done", "while", "until", "{", "}", "!",
];

#[derive(Default)]
struct Reader {
    segments: Vec<Vec<String>>,
    words: Vec<String>,
    word: String,
    /// A quote opened the word, so it exists even when empty.
    started: bool,
    /// The word started as a Windows path: backslashes stay.
    windows_path: bool,
}

impl Reader {
    fn push(&mut self, character: char) {
        self.word.push(character);
        self.started = true;
    }

    fn end_word(&mut self) {
        self.windows_path = false;
        if self.started {
            self.words.push(std::mem::take(&mut self.word));
            self.started = false;
        }
    }

    /// Ends a command. Reserved words that open or close a compound command are not the
    /// command: in `if true; then rm -rf ~; fi` the second command is `rm`.
    fn end_segment(&mut self) {
        self.end_word();
        let words = std::mem::take(&mut self.words);
        let reserved = words
            .iter()
            .take_while(|word| RESERVED.contains(&word.as_str()))
            .count();
        if reserved < words.len() {
            self.segments.push(words[reserved..].to_vec());
        }
    }

    /// A backslash outside quotes keeps the next character as written; before a newline
    /// it joins the lines. A trailing backslash stays.
    fn escape(&mut self, command: &[char], at: usize) -> usize {
        match command.get(at + 1) {
            Some('\n') => at + 2,
            Some(&next) => {
                self.push(next);
                at + 2
            }
            None => {
                self.push('\\');
                at + 1
            }
        }
    }

    /// Single quotes keep every character; returns the position after the closing quote.
    fn single(&mut self, command: &[char], mut at: usize) -> usize {
        self.started = true;
        while let Some(&character) = command.get(at) {
            at += 1;
            if character == '\'' {
                return at;
            }
            self.word.push(character);
        }
        at
    }

    /// Double quotes: a backslash escapes only `$`, `` ` ``, `"`, `\` and a newline, and
    /// stays before anything else.
    fn double(&mut self, command: &[char], mut at: usize) -> usize {
        self.started = true;
        while let Some(&character) = command.get(at) {
            match character {
                '"' => return at + 1,
                '\\' => match command.get(at + 1) {
                    Some('\n') => {
                        at += 2;
                        continue;
                    }
                    Some(&next @ ('$' | '`' | '"' | '\\')) => {
                        self.word.push(next);
                        at += 2;
                        continue;
                    }
                    _ => self.word.push('\\'),
                },
                other => self.word.push(other),
            }
            at += 1;
        }
        at
    }

    /// `$'…'`: Bash's ANSI-C escapes. An escape that decodes to NUL ends the word's text
    /// there, as it does in Bash; the rest up to the closing quote is dropped.
    fn ansi_c(&mut self, command: &[char], mut at: usize) -> usize {
        self.started = true;
        let mut ended = false;
        while let Some(&character) = command.get(at) {
            at += 1;
            let decoded = match character {
                '\'' => return at,
                '\\' => {
                    let (decoded, next) = ansi_c_escape(command, at);
                    at = next;
                    decoded
                }
                other => Some(other),
            };
            match decoded {
                Some('\0') => ended = true,
                Some(decoded) if !ended => self.word.push(decoded),
                _ => {}
            }
        }
        at
    }
}

/// One escape in `$'…'` whose backslash sits before `at`: the character it stands for, or
/// `None` for one that stands for nothing, and the position after it. An unknown escape
/// keeps its backslash, as in Bash, and the following character is read on its own.
fn ansi_c_escape(command: &[char], at: usize) -> (Option<char>, usize) {
    let Some(&kind) = command.get(at) else {
        return (Some('\\'), at);
    };
    let simple = match kind {
        'a' => Some('\u{7}'),
        'b' => Some('\u{8}'),
        'e' | 'E' => Some('\u{1b}'),
        'f' => Some('\u{c}'),
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        'v' => Some('\u{b}'),
        '\\' | '\'' | '"' | '?' => Some(kind),
        _ => None,
    };
    if let Some(simple) = simple {
        return (Some(simple), at + 1);
    }
    let digits = |from: usize, most: usize, radix: u32| {
        let from = from.min(command.len());
        let count = command[from..]
            .iter()
            .take(most)
            .take_while(|c| c.is_digit(radix))
            .count();
        let text: String = command[from..from + count].iter().collect();
        (u32::from_str_radix(&text, radix).ok(), from + count)
    };
    match kind {
        '0'..='7' => {
            let (value, next) = digits(at, 3, 8);
            (value.map(|value| char::from((value & 0xff) as u8)), next)
        }
        'x' | 'u' | 'U' => {
            let most = match kind {
                'x' => 2,
                'u' => 4,
                _ => 8,
            };
            match digits(at + 1, most, 16) {
                (Some(value), next) => (Some(char::from_u32(value).unwrap_or('\u{fffd}')), next),
                (None, _) => (Some('\\'), at),
            }
        }
        'c' => match command.get(at + 1) {
            Some(&control) => (
                char::from_u32(u32::from(control) & 0x1f).or(Some('\u{fffd}')),
                at + 2,
            ),
            None => (Some('\\'), at),
        },
        _ => (Some('\\'), at),
    }
}

#[cfg(test)]
mod tests;
