//! Estimate how text wraps in a box. Glyph widths are averages for proportional fonts, so
//! the estimate flags likely overflow; PowerPoint's own layout remains the reference.

const EMU_PER_POINT: f64 = 12_700.0;
const LINE: f64 = 1.2;

/// Points of inset on each side, horizontally and vertically, as the presentation writes them.
#[derive(Clone, Copy)]
pub(super) struct Insets(pub f64, pub f64);
pub(super) const TEXT_BOX: Insets = Insets(7.2, 3.6);
pub(super) const SHAPE: Insets = Insets(3.6, 3.6);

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
pub(super) fn wrap(text: &str, size: f64, width: f64) -> Vec<String> {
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

/// Points of height the paragraphs need in a box `width_emu` wide.
pub(super) fn height(paragraphs: &[pptx::Paragraph], width_emu: i64, insets: Insets) -> f64 {
    let width = width_emu as f64 / EMU_PER_POINT - 2.0 * insets.0;
    paragraphs
        .iter()
        .map(|p| {
            let size = f64::from(p.size) / 100.0;
            let indent = if p.bullet { 27.0 } else { 0.0 };
            let lines = wrap(&p.text, size, width - indent).len() as f64;
            lines * size * LINE + if p.bullet { 6.0 } else { 0.0 }
        })
        .sum::<f64>()
        + 2.0 * insets.1
}

/// A warning when the paragraphs likely overflow their frame.
pub(super) fn check(
    slide: &str,
    element: &str,
    paragraphs: &[pptx::Paragraph],
    frame: &pptx::Frame,
    insets: Insets,
) -> Option<String> {
    let needed = height(paragraphs, frame.width, insets);
    let available = frame.height as f64 / EMU_PER_POINT;
    (needed > available * 1.02).then(|| {
        format!(
            "slide {slide}: {element} text likely overflows its box ({needed:.0} pt needed, {available:.0} pt available); shorten it or split the slide"
        )
    })
}

/// Text width in points, for sizing diagram shapes.
pub(super) fn width(text: &str, size: f64) -> f64 {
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
    }
}
