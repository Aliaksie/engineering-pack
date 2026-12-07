//! Estimate the width and wrapping of text in proportional fonts. Glyph widths are averages,
//! so callers use the estimate to size boxes and flag likely overflow; the program that
//! renders the text remains the reference.

/// Width of one character in em.
fn advance(c: char) -> f64 {
    match c {
        '\u{1100}'..='\u{115f}'
        | '\u{2e80}'..='\u{a4cf}'
        | '\u{ac00}'..='\u{d7a3}'
        | '\u{f900}'..='\u{faff}'
        | '\u{fe30}'..='\u{fe4f}'
        | '\u{ff00}'..='\u{ff60}'
        | '\u{1f300}'..='\u{1faff}' => 1.0,
        'i' | 'l' | 'j' | 't' | 'f' | 'r' | '.' | ',' | ':' | ';' | '\'' | '|' | '!' | ' ' => 0.3,
        'm' | 'w' | 'M' | 'W' => 0.85,
        c if c.is_uppercase() => 0.66,
        _ => 0.53,
    }
}

/// Lines of text after greedy word wrapping at `width` points for a `size` point font.
pub(crate) fn wrap(text: &str, size: f64, width: f64) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        let mut used = 0.0;
        for word in paragraph.split(' ') {
            let word_width: f64 = word.chars().map(advance).sum::<f64>() * size;
            let space = if line.is_empty() { 0.0 } else { 0.3 * size };
            if !line.is_empty() && used + space + word_width > width {
                lines.push(std::mem::take(&mut line));
                used = 0.0;
            } else if !line.is_empty() {
                line.push(' ');
                used += space;
            }
            // A word wider than the line breaks between characters.
            for c in word.chars() {
                let w = advance(c) * size;
                if used + w > width && !line.is_empty() && word_width > width {
                    lines.push(std::mem::take(&mut line));
                    used = 0.0;
                }
                line.push(c);
                used += w;
            }
        }
        lines.push(line);
    }
    lines
}

/// Width in points of the widest line.
pub(crate) fn width(text: &str, size: f64) -> f64 {
    text.split('\n')
        .map(|line| line.chars().map(advance).sum::<f64>() * size)
        .fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_words_and_wide_scripts() {
        assert_eq!(
            wrap("alpha beta gamma", 10.0, 60.0),
            ["alpha beta", "gamma"]
        );
        assert_eq!(wrap("日本語日本語", 10.0, 30.0).len(), 2);
        assert_eq!(wrap("one\ntwo", 10.0, 500.0), ["one", "two"]);
        assert_eq!(width("ab\nabcd", 10.0), 4.0 * 0.53 * 10.0);
    }
}
