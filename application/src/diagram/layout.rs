//! Place a diagram in an area. Flows use the layered `layout-rs` engine; timelines and
//! sequence diagrams use fixed arithmetic. Coordinates are points from the area's top-left
//! corner, and the same diagram and area always give the same scene.
use super::{Diagram, Edge, Event, Node, NodeShape};
use crate::text_metrics;
use layout::core::{
    base::Orientation,
    format::{ClipHandle, RenderBackend},
    geometry::Point,
    style::StyleAttr,
};
use layout::std_shapes::shapes::{Arrow, Element as LayoutElement, ShapeKind};
use layout::topo::layout::VisualGraph;
use std::collections::{BTreeMap, HashSet};

/// A rectangle in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where a line meets a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Top,
    Left,
    Bottom,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum End {
    /// Attached to the named node; formats that support it keep the line attached when the
    /// node moves.
    Item {
        name: String,
        side: Side,
    },
    Point {
        x: f64,
        y: f64,
    },
}

/// The emphasis of text; each output format chooses the colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Text,
    Muted,
    Accent,
}

/// One paragraph of centred text.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub text: String,
    /// Size in points.
    pub size: f64,
    pub strong: bool,
    pub tone: Tone,
}

/// A placed element. Names are stable ids derived from the specification, such as
/// `node:api`, `edge:api->store` or `event:launch:label`.
#[derive(Clone, Debug)]
pub(crate) enum Item {
    /// An outlined shape with text, such as a flow node or a sequence participant.
    Node {
        name: String,
        shape: NodeShape,
        rect: Rect,
        text: Run,
    },
    /// A filled point of interest without text, such as a timeline event.
    Marker { name: String, rect: Rect },
    Line {
        name: String,
        from: End,
        to: End,
        dashed: bool,
        arrow: bool,
    },
    /// Text beside a line or marker. A backed label sits on a patch of background colour so
    /// the line behind it stays readable.
    Label {
        name: String,
        rect: Rect,
        runs: Vec<Run>,
        backed: bool,
    },
}

impl Item {
    #[cfg(test)]
    pub(crate) fn name(&self) -> &str {
        match self {
            Item::Node { name, .. }
            | Item::Marker { name, .. }
            | Item::Line { name, .. }
            | Item::Label { name, .. } => name,
        }
    }
}

pub(crate) struct Scene {
    pub items: Vec<Item>,
    /// Problems a reader would see, such as text too small to read.
    pub warnings: Vec<String>,
}

/// Place `diagram` in an area `width` × `height` points.
pub(crate) fn layout(diagram: &Diagram, width: f64, height: f64) -> Result<Scene, String> {
    let mut warnings = Vec::new();
    let items = match diagram {
        Diagram::Flow {
            across,
            nodes,
            edges,
        } => flow(*across, nodes, edges, width, height, &mut warnings)?,
        Diagram::Timeline { events } => timeline(events, width, height),
        Diagram::Sequence {
            participants,
            messages,
        } => sequence(participants, messages, width, height),
    };
    Ok(Scene { items, warnings })
}

/// Collects the node boxes the layout engine places; lines and labels are placed here.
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
const MIN_FONT: f64 = 9.0;
/// Clear space kept between node boxes, in points.
const GAP: f64 = 10.0;

/// Layout size of a node in points at the base font size.
fn node_size(node: &Node) -> (f64, f64) {
    let width = (text_metrics::width(&node.label, NODE_FONT) + 24.0).clamp(96.0, 170.0);
    let lines = text_metrics::wrap(&node.label, NODE_FONT, width - 24.0).len() as f64;
    let height = (lines * NODE_FONT * 1.2 + 22.0).max(48.0);
    match node.shape {
        NodeShape::Decision => (width * 1.7, height * 1.9),
        NodeShape::Ellipse => (width * 1.35, height * 1.35),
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

/// Place laid-out boxes in a `width` × `height` area. Box sizes and the distances between box
/// centres scale separately, so the layout engine's generous spacing can shrink before the
/// text does. Takes the largest font, up to 18 pt, at which no boxes overlap; returns that
/// font, which is below [`MIN_FONT`] when the diagram is too dense, and each node's box.
fn fit_flow(
    boxes: &BTreeMap<String, (f64, f64, f64, f64)>,
    width: f64,
    height: f64,
) -> (f64, BTreeMap<String, Rect>) {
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
            ((width - widest) / span_x).min(scale).max(0.0)
        } else {
            0.0
        };
        let sy = if span_y > 0.0 {
            ((height - tallest) / span_y).min(scale).max(0.0)
        } else {
            0.0
        };
        let ox = (width - span_x * sx) / 2.0;
        let oy = (height - span_y * sy) / 2.0;
        let placed: BTreeMap<String, Rect> = boxes
            .iter()
            .map(|(id, (x, y, w, h))| {
                let (cx, cy) = (
                    ox + (x + w / 2.0 - left) * sx,
                    oy + (y + h / 2.0 - top) * sy,
                );
                let rect = Rect {
                    x: cx - w * scale / 2.0,
                    y: cy - h * scale / 2.0,
                    width: w * scale,
                    height: h * scale,
                };
                (id.clone(), rect)
            })
            .collect();
        let fits = widest <= width && tallest <= height;
        let clear = placed.values().enumerate().all(|(i, a)| {
            placed.values().skip(i + 1).all(|b| {
                a.x + a.width + GAP <= b.x
                    || b.x + b.width + GAP <= a.x
                    || a.y + a.height + GAP <= b.y
                    || b.y + b.height + GAP <= a.y
            })
        });
        let font = NODE_FONT * scale;
        if (fits && clear) || font <= MIN_FONT * 0.6 {
            return (font, placed);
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

fn run(text: &str, size: f64, strong: bool, tone: Tone) -> Run {
    Run {
        text: text.to_owned(),
        size,
        strong,
        tone,
    }
}

fn flow(
    across: bool,
    nodes: &[Node],
    edges: &[Edge],
    width: f64,
    height: f64,
    warnings: &mut Vec<String>,
) -> Result<Vec<Item>, String> {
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
    if let Some(missing) = nodes.iter().find(|n| !boxes.0.contains_key(&n.id)) {
        return Err(format!(
            "the layout engine placed no box for node {}; simplify the diagram's edges",
            missing.id
        ));
    }
    let (font, rects) = fit_flow(&boxes.0, width, height);
    if font < MIN_FONT {
        warnings.push(format!(
            "the diagram needs text below {MIN_FONT} pt to fit; split it or remove nodes"
        ));
    }
    let font = font.max(MIN_FONT);
    let mut items: Vec<Item> = nodes
        .iter()
        .map(|n| Item::Node {
            name: format!("node:{}", n.id),
            shape: n.shape,
            rect: rects[&n.id],
            text: run(&n.label, font, false, Tone::Text),
        })
        .collect();
    for (e, name) in edges.iter().zip(edge_names(edges, "edge")) {
        let (a, b) = (rects[&e.from], rects[&e.to]);
        let (dx, dy) = (
            (b.x + b.width / 2.0) - (a.x + a.width / 2.0),
            (b.y + b.height / 2.0) - (a.y + a.height / 2.0),
        );
        // Follow the layout direction; nodes in the same layer connect across it.
        let (forward, backward, ahead) = if across {
            (Side::Right, Side::Left, dx.abs() > a.width / 2.0)
        } else {
            (Side::Bottom, Side::Top, dy.abs() > a.height / 2.0)
        };
        let delta = if across { dx } else { dy };
        let (start, end) = if ahead {
            if delta > 0.0 {
                (forward, backward)
            } else {
                (backward, forward)
            }
        } else if across {
            if dy > 0.0 {
                (Side::Bottom, Side::Top)
            } else {
                (Side::Top, Side::Bottom)
            }
        } else if dx > 0.0 {
            (Side::Right, Side::Left)
        } else {
            (Side::Left, Side::Right)
        };
        items.push(Item::Line {
            name: name.clone(),
            from: End::Item {
                name: format!("node:{}", e.from),
                side: start,
            },
            to: End::Item {
                name: format!("node:{}", e.to),
                side: end,
            },
            dashed: e.dashed,
            arrow: true,
        });
        if !e.label.is_empty() {
            let point = |r: Rect, side| match side {
                Side::Top => (r.x + r.width / 2.0, r.y),
                Side::Bottom => (r.x + r.width / 2.0, r.y + r.height),
                Side::Left => (r.x, r.y + r.height / 2.0),
                Side::Right => (r.x + r.width, r.y + r.height / 2.0),
            };
            let ((x1, y1), (x2, y2)) = (point(a, start), point(b, end));
            let size = font * 0.85;
            let label_width = text_metrics::width(&e.label, size) + 12.0;
            let label_height = size * 1.2 + 8.0;
            items.push(Item::Label {
                name: format!("{name}:label"),
                rect: Rect {
                    x: (x1 + x2) / 2.0 - label_width / 2.0,
                    y: (y1 + y2) / 2.0 - label_height / 2.0,
                    width: label_width,
                    height: label_height,
                },
                runs: vec![run(&e.label, size, false, Tone::Muted)],
                backed: true,
            });
        }
    }
    Ok(items)
}

fn timeline(events: &[Event], width: f64, height: f64) -> Vec<Item> {
    let axis = height / 2.0;
    let mut items = vec![Item::Line {
        name: "timeline:axis".into(),
        from: End::Point { x: 0.0, y: axis },
        to: End::Point { x: width, y: axis },
        dashed: false,
        arrow: true,
    }];
    let step = width / events.len() as f64;
    let marker = 18.0;
    let size = if events.len() > 6 { 14.0 } else { 16.0 };
    for (i, e) in events.iter().enumerate() {
        let cx = step * i as f64 + step / 2.0;
        items.push(Item::Marker {
            name: format!("event:{}", e.id),
            rect: Rect {
                x: cx - marker / 2.0,
                y: axis - marker / 2.0,
                width: marker,
                height: marker,
            },
        });
        let label_height = height / 2.0 - marker;
        let y = if i % 2 == 0 {
            axis - marker - label_height
        } else {
            axis + marker
        };
        items.push(Item::Label {
            name: format!("event:{}:label", e.id),
            rect: Rect {
                x: cx - step * 0.46,
                y,
                width: step * 0.92,
                height: label_height,
            },
            runs: vec![
                run(&e.when, size, true, Tone::Accent),
                run(&e.label, size, false, Tone::Text),
            ],
            backed: false,
        });
    }
    items
}

fn sequence(participants: &[Node], messages: &[Edge], width: f64, height: f64) -> Vec<Item> {
    let column = width / participants.len() as f64;
    let head = 50.4f64.min(height / 5.0);
    let mut centers = BTreeMap::new();
    let mut items = Vec::new();
    for (i, p) in participants.iter().enumerate() {
        let cx = column * i as f64 + column / 2.0;
        centers.insert(p.id.as_str(), cx);
        items.push(Item::Node {
            name: format!("participant:{}", p.id),
            shape: p.shape,
            rect: Rect {
                x: cx - column * 0.4,
                y: 0.0,
                width: column * 0.8,
                height: head,
            },
            text: run(&p.label, 14.0, true, Tone::Text),
        });
    }
    for p in participants {
        items.push(Item::Line {
            name: format!("lifeline:{}", p.id),
            from: End::Item {
                name: format!("participant:{}", p.id),
                side: Side::Bottom,
            },
            to: End::Point {
                x: centers[p.id.as_str()],
                y: height,
            },
            dashed: true,
            arrow: false,
        });
    }
    let step = (height - head) / (messages.len() as f64 + 1.0).max(2.0);
    let size = (step * 0.32).clamp(10.0, 14.0);
    for (j, (m, name)) in messages
        .iter()
        .zip(edge_names(messages, "message"))
        .enumerate()
    {
        let y = head + step * (j as f64 + 1.0);
        let (x1, x2) = (centers[m.from.as_str()], centers[m.to.as_str()]);
        items.push(Item::Line {
            name: name.clone(),
            from: End::Point { x: x1, y },
            to: End::Point { x: x2, y },
            dashed: m.dashed,
            arrow: true,
        });
        if !m.label.is_empty() {
            let label_height = size * 1.2 + 10.0;
            items.push(Item::Label {
                name: format!("{name}:label"),
                rect: Rect {
                    x: x1.min(x2) + (x2 - x1).abs() / 20.0,
                    y: y - label_height,
                    width: (x2 - x1).abs() * 0.9,
                    height: label_height,
                },
                runs: vec![run(&m.label, size, false, Tone::Muted)],
                backed: false,
            });
        }
    }
    items
}
