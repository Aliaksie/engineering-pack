//! Flag slide text that likely overflows its box, using the estimated wrapping in
//! [`crate::text_metrics`] and the insets PowerPoint gives text boxes and shapes.
use crate::text_metrics::wrap;

const EMU_PER_POINT: f64 = 12_700.0;
const LINE: f64 = 1.2;

/// Points of inset on each side, horizontally and vertically, as the presentation writes them.
#[derive(Clone, Copy)]
pub(super) struct Insets(pub f64, pub f64);
pub(super) const TEXT_BOX: Insets = Insets(7.2, 3.6);
pub(super) const SHAPE: Insets = Insets(3.6, 3.6);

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
