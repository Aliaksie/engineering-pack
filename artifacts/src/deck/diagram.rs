//! Draw a diagram scene on a slide as native, editable PowerPoint shapes and connectors.
//!
//! Shapes keep the scene's names, and connectors stay attached to the shapes they join when
//! moved. Theme colours stand in for the scene's tones, and text overflow is checked against
//! the insets PowerPoint gives a shape or text box.
use super::fit;
use crate::diagram::{self, Diagram, End, Item, NodeShape, Rect, Run, Side, Tone};
use pptx::{Align, Color, Connector, Element, Font, Frame, Geometry, Paragraph, Shape, Theme};

const EMU: f64 = 12_700.0;

/// Everything a diagram needs to place itself on a slide.
pub(super) struct Canvas<'a> {
    pub slide: &'a str,
    pub frame: Frame,
    pub theme: &'a Theme,
    pub warnings: &'a mut Vec<String>,
}

pub(super) fn elements(diagram: &Diagram, canvas: &mut Canvas) -> Result<Vec<Element>, String> {
    let (width, height) = (
        canvas.frame.width as f64 / EMU,
        canvas.frame.height as f64 / EMU,
    );
    let scene = diagram::layout(diagram, width, height)?;
    for warning in scene.warnings {
        canvas
            .warnings
            .push(format!("slide {}: {warning}", canvas.slide));
    }
    Ok(scene
        .items
        .into_iter()
        .map(|item| canvas.element(item))
        .collect())
}

fn geometry(shape: NodeShape) -> Geometry {
    match shape {
        NodeShape::Box => Geometry::Rectangle,
        NodeShape::Rounded => Geometry::RoundedRectangle,
        NodeShape::Ellipse => Geometry::Ellipse,
        NodeShape::Decision => Geometry::Diamond,
    }
}

fn side(side: Side) -> pptx::Side {
    match side {
        Side::Top => pptx::Side::Top,
        Side::Left => pptx::Side::Left,
        Side::Bottom => pptx::Side::Bottom,
        Side::Right => pptx::Side::Right,
    }
}

/// Keep a frame on the slide; a label beside an edge node may reach past the diagram area.
fn clamp(frame: Frame) -> Frame {
    let width = frame.width.min(pptx::SLIDE_WIDTH);
    let height = frame.height.min(pptx::SLIDE_HEIGHT);
    Frame {
        x: frame.x.clamp(0, pptx::SLIDE_WIDTH - width),
        y: frame.y.clamp(0, pptx::SLIDE_HEIGHT - height),
        width,
        height,
    }
}

impl Canvas<'_> {
    fn x(&self, x: f64) -> i64 {
        self.frame.x + (x * EMU) as i64
    }

    fn y(&self, y: f64) -> i64 {
        self.frame.y + (y * EMU) as i64
    }

    fn frame(&self, rect: Rect) -> Frame {
        clamp(Frame {
            x: self.x(rect.x),
            y: self.y(rect.y),
            width: (rect.width * EMU) as i64,
            height: (rect.height * EMU) as i64,
        })
    }

    fn end(&self, end: End) -> pptx::End {
        match end {
            End::Item { name, side: s } => pptx::End::Shape {
                name,
                side: side(s),
            },
            End::Point { x, y } => pptx::End::Point {
                x: self.x(x),
                y: self.y(y),
            },
        }
    }

    fn color(&self, tone: Tone) -> Color {
        match tone {
            Tone::Text => self.theme.dark.clone(),
            Tone::Muted => self.theme.dark2.clone(),
            Tone::Accent => self.theme.accents[0].clone(),
        }
    }

    fn paragraph(&self, run: &Run) -> Paragraph {
        Paragraph {
            text: run.text.clone(),
            size: (run.size * 100.0).round() as u32,
            bold: run.strong,
            color: self.color(run.tone),
            font: Font::Body,
            bullet: false,
            align: Align::Center,
        }
    }

    fn check(&mut self, name: &str, paragraphs: &[Paragraph], frame: &Frame, insets: fit::Insets) {
        if let Some(warning) = fit::check(self.slide, name, paragraphs, frame, insets) {
            self.warnings.push(warning);
        }
    }

    fn element(&mut self, item: Item) -> Element {
        match item {
            Item::Node {
                name,
                shape,
                rect,
                text,
            } => {
                let paragraphs = vec![self.paragraph(&text)];
                let inner = self.frame(shape.text_area(rect));
                self.check(&name, &paragraphs, &inner, fit::SHAPE);
                Element::Shape(Shape {
                    name,
                    frame: self.frame(rect),
                    geometry: geometry(shape),
                    paragraphs,
                    fill: Some(self.theme.light2.clone()),
                    line: Some(self.theme.accents[0].clone()),
                })
            }
            Item::Marker { name, rect } => Element::Shape(Shape {
                name,
                frame: self.frame(rect),
                geometry: Geometry::Ellipse,
                paragraphs: vec![],
                fill: Some(self.theme.accents[0].clone()),
                line: None,
            }),
            Item::Line {
                name,
                from,
                to,
                dashed,
                arrow,
            } => Element::Connector(Connector {
                name,
                from: self.end(from),
                to: self.end(to),
                color: self.theme.dark2.clone(),
                width: 19_050,
                dashed,
                arrow,
            }),
            Item::Label {
                name,
                rect,
                runs,
                backed: true,
            } => Element::Shape(Shape {
                name,
                frame: self.frame(rect),
                geometry: Geometry::Rectangle,
                paragraphs: runs.iter().map(|r| self.paragraph(r)).collect(),
                fill: Some(self.theme.light.clone()),
                line: None,
            }),
            Item::Label {
                name,
                rect,
                runs,
                backed: false,
            } => {
                let paragraphs: Vec<Paragraph> = runs.iter().map(|r| self.paragraph(r)).collect();
                let frame = self.frame(rect);
                self.check(&name, &paragraphs, &frame, fit::TEXT_BOX);
                Element::Text(pptx::TextBox {
                    name,
                    frame,
                    paragraphs,
                })
            }
        }
    }
}
