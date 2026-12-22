//! One hook's context under the host's output ceiling. A host replaces or cuts a hook answer
//! over its cap, so the model gets a preview or nothing; a context that would pass the ceiling
//! loses whole pieces instead, least important first, and says which.

/// What a ceiling counts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Unit {
    /// UTF-8 bytes of the text, as a host reads it out of the hook's JSON. At least as many as
    /// its characters, so this also holds a host cap counted in characters.
    Text,
    /// Bytes of the text inside a JSON string, where escapes make it longer.
    Encoded,
}

impl Unit {
    fn cost(self, c: char) -> usize {
        match (self, c) {
            (Self::Encoded, '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}') => 2,
            (Self::Encoded, '\0'..='\u{1f}') => 6,
            _ => c.len_utf8(),
        }
    }

    pub fn measure(self, text: &str) -> usize {
        match self {
            Self::Text => text.len(),
            Self::Encoded => text.chars().map(|c| self.cost(c)).sum(),
        }
    }

    /// The end of the longest prefix of `text` within `room`, between characters.
    fn prefix(self, text: &str, room: usize) -> usize {
        let mut used = 0;
        text.char_indices()
            .find(|(_, c)| {
                used += self.cost(*c);
                used > room
            })
            .map_or(text.len(), |(at, _)| at)
    }
}

/// The most of `unit` a context may take.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ceiling {
    pub bytes: usize,
    pub unit: Unit,
}

/// One part of a hook's context. `rank` orders what stays: lower is kept longer.
pub struct Piece {
    /// What the piece is, in the words the model is told when it is left out.
    pub name: &'static str,
    pub rank: u8,
    pub text: String,
}

#[derive(Debug, PartialEq)]
pub struct Fitted {
    pub text: String,
    /// Names of the pieces left out, in the order they were given.
    pub dropped: Vec<&'static str>,
    /// The one remaining piece was itself larger than the ceiling and was cut.
    pub truncated: bool,
}

const CUT: &str = "\n[truncated; use the runtime checkpoint/route CLI for full data]";

fn joined(pieces: &[&Piece], dropped: &[&'static str]) -> String {
    let mut text = pieces
        .iter()
        .map(|piece| piece.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if !dropped.is_empty() {
        text.push_str(&format!(
            "\n[Craft left out, to stay within the host's hook output limit: {}]",
            dropped.join(", ")
        ));
    }
    text
}

/// `pieces` joined by line, within `ceiling`. Empty pieces are skipped.
pub fn fit(pieces: Vec<Piece>, ceiling: Ceiling) -> Fitted {
    let Ceiling { bytes, unit } = ceiling;
    let mut kept: Vec<&Piece> = pieces.iter().filter(|p| !p.text.is_empty()).collect();
    let mut dropped: Vec<&'static str> = Vec::new();
    loop {
        let text = joined(&kept, &dropped);
        if unit.measure(&text) <= bytes {
            return Fitted {
                text,
                dropped,
                truncated: false,
            };
        }
        if kept.len() <= 1 {
            break;
        }
        // The least important piece goes; among equals, the later one.
        let (at, _) = kept
            .iter()
            .enumerate()
            .max_by_key(|(index, piece)| (piece.rank, *index))
            .expect("more than one piece");
        let gone = kept.remove(at).name;
        // Names stay in the order the pieces were given.
        dropped = pieces
            .iter()
            .map(|piece| piece.name)
            .filter(|name| *name == gone || dropped.contains(name))
            .collect();
    }
    let text = joined(&kept, &dropped);
    let end = unit.prefix(&text, bytes.saturating_sub(unit.measure(CUT)));
    Fitted {
        text: format!("{}{CUT}", &text[..end]),
        dropped,
        truncated: true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: usize) -> Ceiling {
        Ceiling {
            bytes,
            unit: Unit::Text,
        }
    }

    #[test]
    fn an_encoded_ceiling_counts_what_the_json_writer_writes() {
        let all: String = (0..0x250)
            .filter_map(char::from_u32)
            .chain("\u{2028}\u{ffff}\u{1f642}".chars())
            .collect();
        for c in all.chars() {
            let c = c.to_string();
            let written = serde_json::to_string(&c).unwrap().len() - 2;
            assert_eq!(Unit::Encoded.measure(&c), written, "{c:?}");
            assert_eq!(Unit::Text.measure(&c), c.len(), "{c:?}");
        }
        let ceiling = Ceiling {
            bytes: 300,
            unit: Unit::Encoded,
        };
        let long = |text: String| Piece {
            name: "resume",
            rank: 1,
            text,
        };
        let fitted = fit(vec![long(all.repeat(3)), piece("plans", 5, 80)], ceiling);
        assert!(fitted.truncated && fitted.dropped == ["plans"]);
        // Nothing that still fitted was cut: the next character is at most six bytes.
        let used = Unit::Encoded.measure(&fitted.text);
        assert!((295..=300).contains(&used), "{used}");
        // Whole pieces go by the encoded size too: 160 bytes of text, 320 written.
        let pieces = vec![long("\n".repeat(80)), piece("plans", 5, 160)];
        assert_eq!(fit(pieces, ceiling).dropped, ["plans"]);
    }

    fn piece(name: &'static str, rank: u8, bytes: usize) -> Piece {
        Piece {
            name,
            rank,
            text: name[..1].repeat(bytes),
        }
    }

    #[test]
    fn a_context_within_the_ceiling_is_joined_unchanged() {
        let fitted = fit(
            vec![piece("a", 0, 3), piece("b", 5, 0), piece("c", 9, 2)],
            text(6),
        );
        assert_eq!(fitted.text, "aaa\ncc");
        assert!(fitted.dropped.is_empty() && !fitted.truncated);
    }

    #[test]
    fn over_the_ceiling_whole_pieces_go_least_important_first() {
        let pieces = || {
            vec![
                piece("session", 0, 100),
                piece("planning", 7, 400),
                piece("resume", 1, 300),
                piece("plans", 5, 400),
            ]
        };
        let fitted = fit(pieces(), text(900));
        assert_eq!(fitted.dropped, ["planning"]);
        assert!(fitted.text.starts_with(&format!(
            "{}\n{}\n{}\n[Craft left out",
            "s".repeat(100),
            "r".repeat(300),
            "p".repeat(400)
        )));
        assert!(fitted.text.ends_with("limit: planning]") && fitted.text.len() <= 900);
        let fitted = fit(pieces(), text(600));
        assert_eq!(fitted.dropped, ["planning", "plans"]);
        assert!(fitted.text.len() <= 600 && !fitted.truncated);
        // The same pieces always give the same bytes.
        assert_eq!(fit(pieces(), text(600)), fitted);
    }

    #[test]
    fn one_piece_larger_than_the_ceiling_is_cut_at_a_character() {
        // The cut falls inside the four-byte character.
        let room = 200 - CUT.len();
        let long = format!("{}\u{1f642}tail", "x".repeat(room - 2));
        let fitted = fit(
            vec![
                Piece {
                    name: "resume",
                    rank: 1,
                    text: long,
                },
                piece("plans", 5, 80),
            ],
            text(200),
        );
        assert!(fitted.truncated && fitted.text.len() <= 200);
        assert_eq!(fitted.dropped, ["plans"]);
        assert_eq!(fitted.text, format!("{}{CUT}", "x".repeat(room - 2)));
    }
}
