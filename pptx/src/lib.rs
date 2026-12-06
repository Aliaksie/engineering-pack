//! Write editable PowerPoint presentations from a neutral slide model.
//!
//! The model places text boxes, tables, charts, shapes and connectors on 16:9 slides in EMU
//! (914400 per inch). Charts carry an embedded workbook with their own data, so PowerPoint's
//! Edit Data opens the values the chart shows. Elements keep the caller's names, and slides
//! keep theirs, so an edited presentation can still be matched to its source. The same model
//! always produces the same bytes.
mod chart;
mod package;
mod parts;
mod slide;
mod xml;

/// Slide width in EMU (13.333 inches).
pub const SLIDE_WIDTH: i64 = 12_192_000;
/// Slide height in EMU (7.5 inches).
pub const SLIDE_HEIGHT: i64 = 6_858_000;

/// A six-digit RGB colour such as `235374`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Color(String);

impl Color {
    pub fn new(rgb: &str) -> Result<Self, String> {
        let rgb = rgb.strip_prefix('#').unwrap_or(rgb);
        if rgb.len() != 6 || !rgb.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("{rgb} is not a six-digit hex RGB colour"));
        }
        Ok(Self(rgb.to_ascii_uppercase()))
    }
    pub fn rgb(&self) -> &str {
        &self.0
    }
}

/// Theme colours and fonts. Text uses the theme fonts, so replacing the theme restyles it.
#[derive(Clone, Debug)]
pub struct Theme {
    pub dark: Color,
    pub light: Color,
    pub dark2: Color,
    pub light2: Color,
    pub accents: [Color; 6],
    pub heading_font: String,
    pub body_font: String,
}

/// A rectangle in EMU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    Heading,
    Body,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
}

#[derive(Clone, Debug)]
pub struct Paragraph {
    pub text: String,
    /// Size in hundredths of a point.
    pub size: u32,
    pub bold: bool,
    pub color: Color,
    pub font: Font,
    pub bullet: bool,
    pub align: Align,
}

#[derive(Clone, Debug)]
pub struct TextBox {
    pub name: String,
    pub frame: Frame,
    pub paragraphs: Vec<Paragraph>,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub name: String,
    pub frame: Frame,
    /// The first row is the header.
    pub rows: Vec<Vec<String>>,
    pub size: u32,
    pub header_fill: Color,
    pub header_ink: Color,
    pub body_fill: Color,
    pub body_ink: Color,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartKind {
    /// Horizontal bars.
    Bar,
    /// Vertical bars.
    Column,
    Line,
}

#[derive(Clone, Debug)]
pub struct Series {
    pub name: String,
    pub values: Vec<f64>,
}

#[derive(Clone, Debug)]
pub struct Chart {
    pub name: String,
    pub frame: Frame,
    pub kind: ChartKind,
    /// The workbook header above the category column.
    pub category_title: String,
    pub categories: Vec<String>,
    pub series: Vec<Series>,
    /// Series colours, used in turn.
    pub colors: Vec<Color>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Geometry {
    Rectangle,
    RoundedRectangle,
    Ellipse,
    Diamond,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub name: String,
    pub frame: Frame,
    pub geometry: Geometry,
    pub paragraphs: Vec<Paragraph>,
    pub fill: Option<Color>,
    pub line: Option<Color>,
}

/// Where a connection point sits on a shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Left,
    Bottom,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Attached to the named shape on the same slide. PowerPoint keeps the connector attached
    /// when the shape moves.
    Shape { name: String, side: Side },
    /// A free point in EMU.
    Point { x: i64, y: i64 },
}

#[derive(Clone, Debug)]
pub struct Connector {
    pub name: String,
    pub from: End,
    pub to: End,
    pub color: Color,
    /// Width in EMU.
    pub width: i64,
    pub dashed: bool,
    pub arrow: bool,
}

#[derive(Clone, Debug)]
pub enum Element {
    Text(TextBox),
    Table(Table),
    Chart(Chart),
    Shape(Shape),
    Connector(Connector),
}

impl Element {
    pub fn name(&self) -> &str {
        match self {
            Element::Text(e) => &e.name,
            Element::Table(e) => &e.name,
            Element::Chart(e) => &e.name,
            Element::Shape(e) => &e.name,
            Element::Connector(e) => &e.name,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Slide {
    /// Stored as the slide's name, which PowerPoint keeps across edits.
    pub name: String,
    pub elements: Vec<Element>,
    /// Speaker notes, one paragraph per entry.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Presentation {
    pub title: String,
    pub theme: Theme,
    pub slides: Vec<Slide>,
}

/// Sizes beyond these cannot be shown on a slide and stay far below archive limits.
const MAX_SLIDES: usize = 500;
const MAX_ELEMENTS: usize = 400;
const MAX_TABLE_CELLS: usize = 2_000;
const MAX_CHART_POINTS: usize = 10_000;
const MAX_TEXT: usize = 100_000;
const MAX_FONT: usize = 64;

fn check_frame(name: &str, frame: &Frame) -> Result<(), String> {
    let inside = frame.x >= 0
        && frame.y >= 0
        && frame.width > 0
        && frame.height > 0
        && frame.x + frame.width <= SLIDE_WIDTH
        && frame.y + frame.height <= SLIDE_HEIGHT;
    if inside {
        Ok(())
    } else {
        Err(format!("{name} lies outside the slide"))
    }
}

fn check_text(name: &str, text: &str) -> Result<(), String> {
    if text.len() > MAX_TEXT {
        return Err(format!("{name} text exceeds {MAX_TEXT} bytes"));
    }
    Ok(())
}

fn check_paragraphs(name: &str, paragraphs: &[Paragraph]) -> Result<(), String> {
    for p in paragraphs {
        check_text(name, &p.text)?;
        if !(100..=40_000).contains(&p.size) {
            return Err(format!("{name} font size is outside 1–400 pt"));
        }
    }
    Ok(())
}

impl Presentation {
    /// Reject a model PowerPoint could not open or display as described.
    pub fn validate(&self) -> Result<(), String> {
        check_text("title", &self.title)?;
        for font in [&self.theme.heading_font, &self.theme.body_font] {
            if font.trim().is_empty() || font.len() > MAX_FONT || font.chars().any(char::is_control)
            {
                return Err(format!(
                    "theme font must be 1–{MAX_FONT} printable characters"
                ));
            }
        }
        if self.slides.is_empty() || self.slides.len() > MAX_SLIDES {
            return Err(format!("a presentation needs 1–{MAX_SLIDES} slides"));
        }
        let mut slide_names = std::collections::HashSet::new();
        for slide in &self.slides {
            if !slide_names.insert(&slide.name) {
                return Err(format!("duplicate slide name {}", slide.name));
            }
            slide
                .validate()
                .map_err(|e| format!("slide {}: {e}", slide.name))?;
        }
        Ok(())
    }
}

impl Slide {
    fn validate(&self) -> Result<(), String> {
        check_text("slide name", &self.name)?;
        if self.elements.len() > MAX_ELEMENTS {
            return Err(format!("more than {MAX_ELEMENTS} elements"));
        }
        for note in &self.notes {
            check_text("notes", note)?;
        }
        let mut names = std::collections::HashMap::new();
        for element in &self.elements {
            let name = element.name();
            if name.is_empty() || names.insert(name, element).is_some() {
                return Err(format!(
                    "element names must be unique and nonempty: {name:?}"
                ));
            }
        }
        for element in &self.elements {
            match element {
                Element::Text(e) => {
                    check_frame(&e.name, &e.frame)?;
                    check_paragraphs(&e.name, &e.paragraphs)?;
                }
                Element::Shape(e) => {
                    check_frame(&e.name, &e.frame)?;
                    check_paragraphs(&e.name, &e.paragraphs)?;
                }
                Element::Table(e) => {
                    check_frame(&e.name, &e.frame)?;
                    let width = e.rows.first().map_or(0, Vec::len);
                    if width == 0 || e.rows.iter().any(|r| r.len() != width) {
                        return Err(format!("{} rows must share a nonzero width", e.name));
                    }
                    if width * e.rows.len() > MAX_TABLE_CELLS {
                        return Err(format!("{} exceeds {MAX_TABLE_CELLS} cells", e.name));
                    }
                    for cell in e.rows.iter().flatten() {
                        check_text(&e.name, cell)?;
                    }
                }
                Element::Chart(e) => {
                    check_frame(&e.name, &e.frame)?;
                    if e.categories.is_empty() || e.series.is_empty() || e.colors.is_empty() {
                        return Err(format!("{} needs categories, series and colours", e.name));
                    }
                    if e.categories.len() * e.series.len() > MAX_CHART_POINTS {
                        return Err(format!("{} exceeds {MAX_CHART_POINTS} values", e.name));
                    }
                    for s in &e.series {
                        if s.values.len() != e.categories.len()
                            || s.values.iter().any(|v| !v.is_finite())
                        {
                            return Err(format!(
                                "{} series {} needs one finite value per category",
                                e.name, s.name
                            ));
                        }
                    }
                }
                Element::Connector(e) => {
                    for end in [&e.from, &e.to] {
                        match end {
                            End::Shape { name, .. } => {
                                if !matches!(names.get(name.as_str()), Some(Element::Shape(_))) {
                                    return Err(format!(
                                        "{} connects to unknown shape {name}",
                                        e.name
                                    ));
                                }
                            }
                            End::Point { x, y } => {
                                if !(0..=SLIDE_WIDTH).contains(x) || !(0..=SLIDE_HEIGHT).contains(y)
                                {
                                    return Err(format!("{} ends outside the slide", e.name));
                                }
                            }
                        }
                    }
                    if !(1..=127_000).contains(&e.width) {
                        return Err(format!("{} line width is outside 0–10 pt", e.name));
                    }
                }
            }
        }
        Ok(())
    }
}

/// Write the presentation as a `.pptx` archive.
pub fn write(presentation: &Presentation) -> Result<Vec<u8>, String> {
    presentation.validate()?;
    package::write(presentation)
}

#[cfg(test)]
mod tests;
