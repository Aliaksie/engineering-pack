//! Declarative diagrams placed as native, editable PowerPoint shapes and connectors.
//!
//! A flow diagram (architecture, components, process or decision) is laid out by the
//! layered `layout-rs` engine; timelines and sequence diagrams use fixed arithmetic. Shapes
//! carry their source ids as names and connectors stay attached to them when moved.
use super::{fit, identifier, text};
use layout::core::{
    base::Orientation,
    format::{ClipHandle, RenderBackend},
    geometry::Point,
    style::StyleAttr,
};
use layout::std_shapes::shapes::{Arrow, Element as LayoutElement, ShapeKind};
use layout::topo::layout::VisualGraph;
use pptx::{
    Align, Color, Connector, Element, End, Font, Frame, Geometry, Paragraph, Shape, Side, Theme,
};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

const EMU: f64 = 12_700.0;
const MAX_NODES: usize = 30;
const MAX_EDGES: usize = 60;
const MAX_EVENTS: usize = 10;
const MAX_PARTICIPANTS: usize = 8;
const MAX_MESSAGES: usize = 14;

pub(super) struct Node {
    pub id: String,
    pub label: String,
    pub geometry: Geometry,
}

pub(super) struct Edge {
    pub id: Option<String>,
    pub from: String,
    pub to: String,
    pub label: String,
    pub dashed: bool,
}

pub(super) struct Event {
    pub id: String,
    pub when: String,
    pub label: String,
}

pub(super) enum Diagram {
    Flow {
        across: bool,
        nodes: Vec<Node>,
        edges: Vec<Edge>,
    },
    Timeline {
        events: Vec<Event>,
    },
    Sequence {
        participants: Vec<Node>,
        messages: Vec<Edge>,
    },
}

fn list<'a>(value: &'a Value, key: &str, max: usize) -> Result<&'a Vec<Value>, String> {
    let items = value[key]
        .as_array()
        .ok_or_else(|| format!("diagram {key} must be an array"))?;
    if items.len() > max {
        return Err(format!(
            "diagram {key} exceeds {max}; split the diagram across slides"
        ));
    }
    Ok(items)
}

fn optional(value: &Value, key: &str) -> Result<String, String> {
    match value.get(key) {
        None => Ok(String::new()),
        Some(v) => v
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{key} must be a string")),
    }
}

fn nodes(value: &Value, key: &str, max: usize) -> Result<Vec<Node>, String> {
    let mut seen = HashSet::new();
    let items = list(value, key, max)?;
    if items.is_empty() {
        return Err(format!("diagram {key} must not be empty"));
    }
    items
        .iter()
        .map(|n| {
            let id = identifier(n, "id")?;
            if !seen.insert(id.clone()) {
                return Err(format!("duplicate diagram id {id}"));
            }
            let geometry = match n.get("shape").map(Value::as_str) {
                None | Some(Some("box")) => Geometry::Rectangle,
                Some(Some("rounded")) => Geometry::RoundedRectangle,
                Some(Some("ellipse")) => Geometry::Ellipse,
                Some(Some("decision")) => Geometry::Diamond,
                Some(_) => {
                    return Err(format!(
                        "{id}: shape must be box, rounded, ellipse or decision"
                    ));
                }
            };
            Ok(Node {
                label: text(n, "label")?.to_owned(),
                id,
                geometry,
            })
        })
        .collect()
}

fn edges(value: &Value, key: &str, max: usize, ids: &HashSet<&str>) -> Result<Vec<Edge>, String> {
    let mut seen = HashSet::new();
    list(value, key, max)?
        .iter()
        .map(|e| {
            let id = match e.get("id") {
                None => None,
                Some(_) => Some(identifier(e, "id")?),
            };
            if let Some(id) = &id
                && !seen.insert(id.clone())
            {
                return Err(format!("duplicate diagram id {id}"));
            }
            let (from, to) = (text(e, "from")?.to_owned(), text(e, "to")?.to_owned());
            for end in [&from, &to] {
                if !ids.contains(end.as_str()) {
                    return Err(format!("{key} reference unknown id {end}"));
                }
            }
            if from == to {
                return Err(format!("{key} from {from} to itself are not supported"));
            }
            let dashed = match e.get("style").map(Value::as_str) {
                None | Some(Some("solid")) => false,
                Some(Some("dashed")) => true,
                Some(_) => return Err("style must be solid or dashed".into()),
            };
            Ok(Edge {
                id,
                from,
                to,
                label: optional(e, "label")?,
                dashed,
            })
        })
        .collect()
}

pub(super) fn parse(value: &Value) -> Result<Diagram, String> {
    if !value.is_object() {
        return Err("diagram must be an object or a path to a .json file".into());
    }
    match text(value, "kind")? {
        "flow" => {
            let across = match value.get("direction").map(Value::as_str) {
                None | Some(Some("right")) => true,
                Some(Some("down")) => false,
                Some(_) => return Err("direction must be right or down".into()),
            };
            let nodes = nodes(value, "nodes", MAX_NODES)?;
            let ids = nodes.iter().map(|n| n.id.as_str()).collect();
            let edges = edges(value, "edges", MAX_EDGES, &ids)?;
            Ok(Diagram::Flow {
                across,
                nodes,
                edges,
            })
        }
        "timeline" => {
            let mut seen = HashSet::new();
            let items = list(value, "events", MAX_EVENTS)?;
            if items.is_empty() {
                return Err("diagram events must not be empty".into());
            }
            let events = items
                .iter()
                .map(|e| {
                    let id = identifier(e, "id")?;
                    if !seen.insert(id.clone()) {
                        return Err(format!("duplicate diagram id {id}"));
                    }
                    Ok(Event {
                        id,
                        when: text(e, "when")?.to_owned(),
                        label: text(e, "label")?.to_owned(),
                    })
                })
                .collect::<Result<_, String>>()?;
            Ok(Diagram::Timeline { events })
        }
        "sequence" => {
            let participants = nodes(value, "participants", MAX_PARTICIPANTS)?;
            let ids = participants.iter().map(|n| n.id.as_str()).collect();
            let messages = edges(value, "messages", MAX_MESSAGES, &ids)?;
            Ok(Diagram::Sequence {
                participants,
                messages,
            })
        }
        other => Err(format!(
            "unknown diagram kind {other}; use flow, timeline or sequence"
        )),
    }
}

/// Everything a diagram needs to place itself on a slide.
pub(super) struct Canvas<'a> {
    pub slide: &'a str,
    pub frame: Frame,
    pub theme: &'a Theme,
    pub warnings: &'a mut Vec<String>,
}

impl Canvas<'_> {
    fn paragraph(&self, text: &str, size: f64, bold: bool, color: &Color) -> Paragraph {
        Paragraph {
            text: text.to_owned(),
            size: (size * 100.0).round() as u32,
            bold,
            color: color.clone(),
            font: Font::Body,
            bullet: false,
            align: Align::Center,
        }
    }

    fn node(
        &mut self,
        name: String,
        frame: Frame,
        geometry: Geometry,
        paragraphs: Vec<Paragraph>,
    ) -> Element {
        // Text inside a diamond or ellipse has less room than the frame.
        let inner = match geometry {
            Geometry::Diamond => Frame {
                width: frame.width / 2,
                height: frame.height / 2,
                ..frame
            },
            Geometry::Ellipse => Frame {
                width: frame.width * 7 / 10,
                height: frame.height * 7 / 10,
                ..frame
            },
            _ => frame,
        };
        if let Some(warning) = fit::check(self.slide, &name, &paragraphs, &inner, fit::SHAPE) {
            self.warnings.push(warning);
        }
        Element::Shape(Shape {
            name,
            frame,
            geometry,
            paragraphs,
            fill: Some(self.theme.light2.clone()),
            line: Some(self.theme.accents[0].clone()),
        })
    }

    fn line(&self, name: String, from: End, to: End, dashed: bool, arrow: bool) -> Element {
        Element::Connector(Connector {
            name,
            from,
            to,
            color: self.theme.dark2.clone(),
            width: 19_050,
            dashed,
            arrow,
        })
    }

    /// A label on a white patch so the line behind it stays readable.
    fn label(&mut self, name: String, text: &str, size: f64, cx: i64, cy: i64) -> Element {
        let width = ((fit::width(text, size) + 12.0) * EMU) as i64;
        let height = ((size * 1.2 + 8.0) * EMU) as i64;
        let frame = clamp(Frame {
            x: cx - width / 2,
            y: cy - height / 2,
            width,
            height,
        });
        let paragraph = self.paragraph(text, size, false, &self.theme.dark2);
        Element::Shape(Shape {
            name,
            frame,
            geometry: Geometry::Rectangle,
            paragraphs: vec![paragraph],
            fill: Some(self.theme.light.clone()),
            line: None,
        })
    }
}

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

/// Collects the node boxes the layout engine places; lines and labels are drawn natively.
struct Boxes(BTreeMap<String, (f64, f64, f64, f64)>);

impl RenderBackend for Boxes {
    fn draw_rect(
        &mut self,
        xy: Point,
        size: Point,
        _: &StyleAttr,
        properties: Option<String>,
        _: Option<ClipHandle>,
    ) {
        if let Some(id) = properties {
            self.0.insert(id, (xy.x, xy.y, size.x, size.y));
        }
    }
    fn draw_line(&mut self, _: Point, _: Point, _: &StyleAttr, _: Option<String>) {}
    fn draw_circle(&mut self, _: Point, _: Point, _: &StyleAttr, _: Option<String>) {}
    fn draw_text(&mut self, _: Point, _: &str, _: &StyleAttr) {}
    fn draw_arrow(
        &mut self,
        _: &[(Point, Point)],
        _: bool,
        _: (bool, bool),
        _: &StyleAttr,
        _: Option<String>,
        _: &str,
    ) {
    }
    fn create_clip(&mut self, _: Point, _: Point, _: usize) -> ClipHandle {
        0
    }
}

const NODE_FONT: f64 = 14.0;

/// Layout size of a node in points at the base font size.
fn node_size(node: &Node) -> (f64, f64) {
    let width = (fit::width(&node.label, NODE_FONT) + 24.0).clamp(96.0, 170.0);
    let lines = fit::wrap(&node.label, NODE_FONT, width - 24.0).len() as f64;
    let height = (lines * NODE_FONT * 1.2 + 22.0).max(48.0);
    match node.geometry {
        Geometry::Diamond => (width * 1.7, height * 1.9),
        Geometry::Ellipse => (width * 1.35, height * 1.35),
        _ => (width, height),
    }
}

fn edge_names(edges: &[Edge], prefix: &str) -> Vec<String> {
    let mut used = HashSet::new();
    edges
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let base = match &e.id {
                Some(id) => format!("{prefix}:{id}"),
                None if prefix == "message" => format!("message:{}", i + 1),
                None => format!("{prefix}:{}->{}", e.from, e.to),
            };
            let mut name = base.clone();
            let mut n = 2;
            while !used.insert(name.clone()) {
                name = format!("{base}#{n}");
                n += 1;
            }
            name
        })
        .collect()
}

const MIN_FONT: f64 = 9.0;
/// Clear space kept between node boxes, in points.
const GAP: f64 = 10.0;

/// Place laid-out boxes in `frame`. Box sizes and the distances between box centres scale
/// separately, so the layout engine's generous spacing can shrink before the text does. Takes
/// the largest font, up to 18 pt, at which no boxes overlap; returns that font, which is below
/// [`MIN_FONT`] when the diagram is too dense, and each node's frame.
fn fit_flow(
    boxes: &BTreeMap<String, (f64, f64, f64, f64)>,
    frame: Frame,
) -> (f64, BTreeMap<String, Frame>) {
    let (fw, fh) = (frame.width as f64 / EMU, frame.height as f64 / EMU);
    let centers: Vec<(f64, f64)> = boxes
        .values()
        .map(|(x, y, w, h)| (x + w / 2.0, y + h / 2.0))
        .collect();
    let span = |axis: fn(&(f64, f64)) -> f64| {
        let values = centers.iter().map(axis);
        let low = values.clone().fold(f64::MAX, f64::min);
        (low, values.fold(f64::MIN, f64::max) - low)
    };
    let ((left, span_x), (top, span_y)) = (span(|c| c.0), span(|c| c.1));
    let mut scale = 18.0 / NODE_FONT;
    loop {
        let (widest, tallest) = boxes.values().fold((0f64, 0f64), |(a, b), (_, _, w, h)| {
            (a.max(w * scale), b.max(h * scale))
        });
        // Spread centres no further apart than the layout scaled with the text.
        let sx = if span_x > 0.0 {
            ((fw - widest) / span_x).min(scale).max(0.0)
        } else {
            0.0
        };
        let sy = if span_y > 0.0 {
            ((fh - tallest) / span_y).min(scale).max(0.0)
        } else {
            0.0
        };
        let ox = (fw - span_x * sx) / 2.0;
        let oy = (fh - span_y * sy) / 2.0;
        let placed: BTreeMap<String, (f64, f64, f64, f64)> = boxes
            .iter()
            .map(|(id, (x, y, w, h))| {
                let (cx, cy) = (
                    ox + (x + w / 2.0 - left) * sx,
                    oy + (y + h / 2.0 - top) * sy,
                );
                (
                    id.clone(),
                    (
                        cx - w * scale / 2.0,
                        cy - h * scale / 2.0,
                        w * scale,
                        h * scale,
                    ),
                )
            })
            .collect();
        let fits = widest <= fw && tallest <= fh;
        let clear = placed.values().enumerate().all(|(i, a)| {
            placed.values().skip(i + 1).all(|b| {
                a.0 + a.2 + GAP <= b.0
                    || b.0 + b.2 + GAP <= a.0
                    || a.1 + a.3 + GAP <= b.1
                    || b.1 + b.3 + GAP <= a.1
            })
        });
        let font = NODE_FONT * scale;
        if (fits && clear) || font <= MIN_FONT * 0.6 {
            let frames = placed
                .into_iter()
                .map(|(id, (x, y, w, h))| {
                    let f = Frame {
                        x: frame.x + (x * EMU) as i64,
                        y: frame.y + (y * EMU) as i64,
                        width: (w * EMU) as i64,
                        height: (h * EMU) as i64,
                    };
                    (id, clamp(f))
                })
                .collect();
            return (font, frames);
        }
        scale *= 0.95;
    }
}

/// The edges the layout engine ranks: one per pair of nodes, without labels and without an
/// edge that would close a cycle. Every edge is still drawn. `layout-rs` 0.1.3 fails an
/// internal assertion on some graphs with labelled edges or with repeated and cyclic edges;
/// this input form held across 40,000 generated graphs of up to 30 nodes.
fn layout_edges(edges: &[Edge]) -> Vec<(&str, &str)> {
    let mut pairs = HashSet::new();
    let mut next: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut kept = Vec::new();
    for e in edges {
        let (from, to) = (e.from.as_str(), e.to.as_str());
        if !pairs.insert((from.min(to), from.max(to))) {
            continue;
        }
        let mut stack = vec![to];
        let mut seen = HashSet::new();
        let mut closes_cycle = false;
        while let Some(node) = stack.pop() {
            if node == from {
                closes_cycle = true;
                break;
            }
            if seen.insert(node) {
                stack.extend(next.get(node).into_iter().flatten());
            }
        }
        if !closes_cycle {
            next.entry(from).or_default().push(to);
            kept.push((from, to));
        }
    }
    kept
}

fn flow(canvas: &mut Canvas, across: bool, nodes: &[Node], edges: &[Edge]) -> Vec<Element> {
    let orientation = if across {
        Orientation::LeftToRight
    } else {
        Orientation::TopToBottom
    };
    let mut graph = VisualGraph::new(orientation);
    let handles: BTreeMap<&str, _> = nodes
        .iter()
        .map(|n| {
            let (w, h) = node_size(n);
            let element = LayoutElement::create_with_properties(
                ShapeKind::new_box(""),
                StyleAttr::simple(),
                orientation,
                Point::new(w, h),
                n.id.clone(),
            );
            (n.id.as_str(), graph.add_node(element))
        })
        .collect();
    for (from, to) in layout_edges(edges) {
        graph.add_edge(Arrow::simple(""), handles[from], handles[to]);
    }
    let mut boxes = Boxes(BTreeMap::new());
    graph.do_it(false, false, false, &mut boxes);
    let frame = canvas.frame;
    let (font, frames) = fit_flow(&boxes.0, frame);
    if font < MIN_FONT {
        canvas.warnings.push(format!(
            "slide {}: the diagram needs text below {MIN_FONT} pt to fit; split it across slides or remove nodes",
            canvas.slide
        ));
    }
    let font = font.max(MIN_FONT);
    let mut elements = Vec::new();
    for n in nodes {
        let f = frames[&n.id];
        let paragraph = canvas.paragraph(&n.label, font, false, &canvas.theme.dark);
        elements.push(canvas.node(format!("node:{}", n.id), f, n.geometry, vec![paragraph]));
    }
    for (e, name) in edges.iter().zip(edge_names(edges, "edge")) {
        let (a, b) = (frames[&e.from], frames[&e.to]);
        let (dx, dy) = (
            (b.x + b.width / 2) - (a.x + a.width / 2),
            (b.y + b.height / 2) - (a.y + a.height / 2),
        );
        // Follow the layout direction; nodes in the same layer connect across it.
        let (forward, backward, ahead) = if across {
            (Side::Right, Side::Left, dx.abs() > a.width / 2)
        } else {
            (Side::Bottom, Side::Top, dy.abs() > a.height / 2)
        };
        let delta = if across { dx } else { dy };
        let (start, end) = if ahead {
            if delta > 0 {
                (forward, backward)
            } else {
                (backward, forward)
            }
        } else if across {
            if dy > 0 {
                (Side::Bottom, Side::Top)
            } else {
                (Side::Top, Side::Bottom)
            }
        } else if dx > 0 {
            (Side::Right, Side::Left)
        } else {
            (Side::Left, Side::Right)
        };
        elements.push(canvas.line(
            name.clone(),
            End::Shape {
                name: format!("node:{}", e.from),
                side: start,
            },
            End::Shape {
                name: format!("node:{}", e.to),
                side: end,
            },
            e.dashed,
            true,
        ));
        if !e.label.is_empty() {
            let point = |f: Frame, side| match side {
                Side::Top => (f.x + f.width / 2, f.y),
                Side::Bottom => (f.x + f.width / 2, f.y + f.height),
                Side::Left => (f.x, f.y + f.height / 2),
                Side::Right => (f.x + f.width, f.y + f.height / 2),
            };
            let ((x1, y1), (x2, y2)) = (point(a, start), point(b, end));
            elements.push(canvas.label(
                format!("{name}:label"),
                &e.label,
                font * 0.85,
                (x1 + x2) / 2,
                (y1 + y2) / 2,
            ));
        }
    }
    elements
}

fn timeline(canvas: &mut Canvas, events: &[Event]) -> Vec<Element> {
    let frame = canvas.frame;
    let axis = frame.y + frame.height / 2;
    let mut elements = vec![canvas.line(
        "timeline:axis".into(),
        End::Point {
            x: frame.x,
            y: axis,
        },
        End::Point {
            x: frame.x + frame.width,
            y: axis,
        },
        false,
        true,
    )];
    let step = frame.width / events.len() as i64;
    let marker = 228_600;
    let size = if events.len() > 6 { 14.0 } else { 16.0 };
    for (i, e) in events.iter().enumerate() {
        let cx = frame.x + step * i as i64 + step / 2;
        let theme = canvas.theme;
        elements.push(Element::Shape(Shape {
            name: format!("event:{}", e.id),
            frame: Frame {
                x: cx - marker / 2,
                y: axis - marker / 2,
                width: marker,
                height: marker,
            },
            geometry: Geometry::Ellipse,
            paragraphs: vec![],
            fill: Some(theme.accents[0].clone()),
            line: None,
        }));
        let height = frame.height / 2 - marker;
        let y = if i % 2 == 0 {
            axis - marker - height
        } else {
            axis + marker
        };
        let label = Frame {
            x: cx - step * 46 / 100,
            y,
            width: step * 92 / 100,
            height,
        };
        let paragraphs = vec![
            canvas.paragraph(&e.when, size, true, &theme.accents[0]),
            canvas.paragraph(&e.label, size, false, &theme.dark),
        ];
        let name = format!("event:{}:label", e.id);
        if let Some(warning) = fit::check(canvas.slide, &name, &paragraphs, &label, fit::TEXT_BOX) {
            canvas.warnings.push(warning);
        }
        elements.push(Element::Text(pptx::TextBox {
            name,
            frame: label,
            paragraphs,
        }));
    }
    elements
}

fn sequence(canvas: &mut Canvas, participants: &[Node], messages: &[Edge]) -> Vec<Element> {
    let frame = canvas.frame;
    let column = frame.width / participants.len() as i64;
    let head = 640_080.min(frame.height / 5);
    let mut centers = BTreeMap::new();
    let mut elements = Vec::new();
    for (i, p) in participants.iter().enumerate() {
        let cx = frame.x + column * i as i64 + column / 2;
        centers.insert(p.id.as_str(), cx);
        let f = Frame {
            x: cx - column * 4 / 10,
            y: frame.y,
            width: column * 8 / 10,
            height: head,
        };
        let paragraph = canvas.paragraph(&p.label, 14.0, true, &canvas.theme.dark);
        elements.push(canvas.node(
            format!("participant:{}", p.id),
            f,
            p.geometry,
            vec![paragraph],
        ));
    }
    for p in participants {
        elements.push(canvas.line(
            format!("lifeline:{}", p.id),
            End::Shape {
                name: format!("participant:{}", p.id),
                side: Side::Bottom,
            },
            End::Point {
                x: centers[p.id.as_str()],
                y: frame.y + frame.height,
            },
            true,
            false,
        ));
    }
    let top = frame.y + head;
    let step = (frame.height - head) / (messages.len() as i64 + 1).max(2);
    let size = (step as f64 / EMU * 0.32).clamp(10.0, 14.0);
    for (j, (m, name)) in messages
        .iter()
        .zip(edge_names(messages, "message"))
        .enumerate()
    {
        let y = top + step * (j as i64 + 1);
        let (x1, x2) = (centers[m.from.as_str()], centers[m.to.as_str()]);
        elements.push(canvas.line(
            name.clone(),
            End::Point { x: x1, y },
            End::Point { x: x2, y },
            m.dashed,
            true,
        ));
        if !m.label.is_empty() {
            let width = (x2 - x1).abs() * 9 / 10;
            let height = ((size * 1.2 + 10.0) * EMU) as i64;
            let paragraph = canvas.paragraph(&m.label, size, false, &canvas.theme.dark2);
            let label = Frame {
                x: x1.min(x2) + (x2 - x1).abs() / 20,
                y: y - height,
                width,
                height,
            };
            let label_name = format!("{name}:label");
            if let Some(warning) = fit::check(
                canvas.slide,
                &label_name,
                std::slice::from_ref(&paragraph),
                &label,
                fit::TEXT_BOX,
            ) {
                canvas.warnings.push(warning);
            }
            elements.push(Element::Text(pptx::TextBox {
                name: label_name,
                frame: label,
                paragraphs: vec![paragraph],
            }));
        }
    }
    elements
}

pub(super) fn elements(diagram: &Diagram, canvas: &mut Canvas) -> Vec<Element> {
    match diagram {
        Diagram::Flow {
            across,
            nodes,
            edges,
        } => flow(canvas, *across, nodes, edges),
        Diagram::Timeline { events } => timeline(canvas, events),
        Diagram::Sequence {
            participants,
            messages,
        } => sequence(canvas, participants, messages),
    }
}
