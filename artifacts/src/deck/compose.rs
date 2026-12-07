//! Place each slide's content for its layout on a 16:9 slide.
use super::{Layout, SlideSpec, data, diagram, fit};
use pptx::{
    Align, Chart, Color, Element, Font, Frame, Paragraph, Presentation, Series, Slide, Table,
    TextBox, Theme,
};

const MARGIN: i64 = 580_000;
const WIDTH: i64 = pptx::SLIDE_WIDTH - 2 * MARGIN;
const CONTENT: i64 = 1_480_000;
const FOOTER: i64 = 6_380_000;

fn frame(y: i64, height: i64) -> Frame {
    Frame {
        x: MARGIN,
        y,
        width: WIDTH,
        height,
    }
}

fn paragraph(text: &str, size: u32, color: &Color, font: Font, bullet: bool) -> Paragraph {
    Paragraph {
        text: text.to_owned(),
        size,
        bold: font == Font::Heading,
        color: color.clone(),
        font,
        bullet,
        align: Align::Left,
    }
}

struct Page<'a> {
    spec: &'a SlideSpec,
    theme: &'a Theme,
    elements: Vec<Element>,
    warnings: &'a mut Vec<String>,
}

impl Page<'_> {
    fn text(&mut self, name: &str, frame: Frame, paragraphs: Vec<Paragraph>) {
        if let Some(warning) = fit::check(&self.spec.id, name, &paragraphs, &frame, fit::TEXT_BOX) {
            self.warnings.push(warning);
        }
        self.elements.push(Element::Text(TextBox {
            name: name.to_owned(),
            frame,
            paragraphs,
        }));
    }

    fn bullets(&mut self, name: &str, frame: Frame, lines: &[String], size: u32) {
        let ink = &self.theme.dark;
        let paragraphs = lines
            .iter()
            .map(|l| paragraph(l, size, ink, Font::Body, true))
            .collect();
        self.text(name, frame, paragraphs);
    }

    /// The bottom of the content area, above the sources line when there is one.
    fn bottom(&self) -> i64 {
        if self.spec.sources.is_empty() {
            FOOTER
        } else {
            FOOTER - 120_000
        }
    }

    /// Optional lead text above a chart, table or diagram; returns where that content starts.
    fn lead(&mut self) -> i64 {
        if self.spec.body.is_empty() {
            return CONTENT;
        }
        let ink = &self.theme.dark;
        let paragraphs = self
            .spec
            .body
            .iter()
            .map(|l| paragraph(l, 2000, ink, Font::Body, false))
            .collect();
        self.text("body", frame(CONTENT, 760_000), paragraphs);
        CONTENT + 820_000
    }

    fn table(&mut self, top: i64) {
        let rows = &self.spec.table;
        let size = if rows.len() > 8 { 1200 } else { 1600 };
        let bottom = self.bottom();
        let row_height = ((bottom - top) / rows.len() as i64).min(520_000);
        let f = Frame {
            height: row_height * rows.len() as i64,
            ..frame(top, 1)
        };
        let column = f.width / rows[0].len() as i64;
        let ink = &self.theme.dark;
        let cell_frame = Frame {
            x: 0,
            y: 0,
            width: column,
            height: row_height,
        };
        // One warning per table, naming the first cell, however many cells overflow.
        let mut overflowing = rows.iter().enumerate().flat_map(|(r, row)| {
            row.iter().enumerate().filter_map(move |(c, cell)| {
                let p = paragraph(cell, size, ink, Font::Body, false);
                fit::check("", "", &[p], &cell_frame, fit::TEXT_BOX).map(|_| (r + 1, c + 1))
            })
        });
        if let Some((row, column)) = overflowing.next() {
            let more = overflowing.count();
            let others = if more > 0 {
                format!(" and {more} more cells")
            } else {
                String::new()
            };
            self.warnings.push(format!(
                "slide {}: table text likely overflows row {row} column {column}{others}; shorten the cells or split the table",
                self.spec.id
            ));
        }
        self.elements.push(Element::Table(Table {
            name: "table".into(),
            frame: f,
            rows: rows.clone(),
            size,
            header_fill: self.theme.accents[0].clone(),
            header_ink: self.theme.light.clone(),
            body_fill: self.theme.light2.clone(),
            body_ink: self.theme.dark.clone(),
        }));
    }

    fn chart(&mut self, top: i64) {
        let rows = &self.spec.table;
        let header = &rows[0];
        self.elements.push(Element::Chart(Chart {
            name: "chart".into(),
            frame: frame(top, self.bottom() - top),
            kind: self.spec.chart,
            category_title: header[0].clone(),
            categories: rows[1..].iter().map(|r| r[0].clone()).collect(),
            series: (1..header.len())
                .map(|c| Series {
                    name: header[c].clone(),
                    values: rows[1..]
                        .iter()
                        .map(|r| data::number(&r[c]).expect("validated chart value"))
                        .collect(),
                })
                .collect(),
            colors: self.theme.accents.to_vec(),
        }));
    }
}

fn slide(spec: &SlideSpec, theme: &Theme, warnings: &mut Vec<String>) -> Result<Slide, String> {
    let mut page = Page {
        spec,
        theme,
        elements: Vec::new(),
        warnings,
    };
    let accent = &theme.accents[0];
    if spec.layout == Layout::Title {
        page.text(
            "title",
            frame(1_900_000, 1_700_000),
            vec![paragraph(&spec.title, 4000, accent, Font::Heading, false)],
        );
        let subtitle = spec
            .body
            .iter()
            .map(|l| paragraph(l, 2200, &theme.dark2, Font::Body, false))
            .collect::<Vec<_>>();
        if !subtitle.is_empty() {
            page.text("body", frame(3_700_000, 1_500_000), subtitle);
        }
        if !spec.table.is_empty() {
            page.table(5_300_000);
        }
    } else {
        page.text(
            "title",
            frame(360_000, 1_000_000),
            vec![paragraph(&spec.title, 3000, accent, Font::Heading, false)],
        );
        let bottom = page.bottom();
        match spec.layout {
            Layout::Takeaway | Layout::Decision => {
                let size = if spec.layout == Layout::Decision {
                    2800
                } else {
                    2400
                };
                if !spec.body.is_empty() {
                    let height = if spec.table.is_empty() {
                        bottom - CONTENT
                    } else {
                        1_400_000
                    };
                    page.bullets("body", frame(CONTENT, height), &spec.body, size);
                }
                if !spec.table.is_empty() {
                    page.table(if spec.body.is_empty() {
                        CONTENT
                    } else {
                        CONTENT + 1_500_000
                    });
                }
            }
            Layout::Comparison if spec.table.is_empty() && spec.body.len() >= 2 => {
                let mid = spec.body.len().div_ceil(2);
                let half = (WIDTH - 260_000) / 2;
                for (i, (name, lines)) in [
                    ("body-left", &spec.body[..mid]),
                    ("body-right", &spec.body[mid..]),
                ]
                .into_iter()
                .enumerate()
                {
                    let f = Frame {
                        x: MARGIN + i as i64 * (half + 260_000),
                        y: CONTENT,
                        width: half,
                        height: bottom - CONTENT,
                    };
                    page.bullets(name, f, lines, 2200);
                }
            }
            Layout::Comparison => {
                if spec.table.is_empty() {
                    page.bullets("body", frame(CONTENT, bottom - CONTENT), &spec.body, 2200);
                } else {
                    let top = page.lead();
                    page.table(top);
                }
            }
            Layout::Chart => {
                let top = page.lead();
                page.chart(top);
            }
            Layout::Diagram => {
                let top = page.lead();
                let mut canvas = diagram::Canvas {
                    slide: &spec.id,
                    frame: Frame {
                        x: MARGIN + 100_000,
                        y: top + 60_000,
                        width: WIDTH - 200_000,
                        height: bottom - top - 120_000,
                    },
                    theme,
                    warnings: page.warnings,
                };
                let shapes =
                    diagram::elements(spec.diagram.as_ref().expect("diagram slide"), &mut canvas)
                        .map_err(|e| format!("slide {}: {e}", spec.id))?;
                page.elements.extend(shapes);
            }
            Layout::Title => unreachable!(),
        }
    }
    if !spec.sources.is_empty() {
        let line = format!("Sources: {}", spec.sources.join("; "));
        page.text(
            "sources",
            frame(FOOTER, 360_000),
            vec![paragraph(&line, 1000, &theme.dark2, Font::Body, false)],
        );
    }
    Ok(Slide {
        name: spec.id.clone(),
        elements: page.elements,
        notes: spec.notes.clone(),
    })
}

pub(super) fn presentation(
    title: &str,
    theme: Theme,
    slides: &[SlideSpec],
) -> Result<(Presentation, Vec<String>), String> {
    let mut warnings = Vec::new();
    let slides = slides
        .iter()
        .map(|s| slide(s, &theme, &mut warnings))
        .collect::<Result<_, _>>()?;
    let presentation = Presentation {
        title: title.to_owned(),
        theme,
        slides,
    };
    presentation.validate()?;
    Ok((presentation, warnings))
}
