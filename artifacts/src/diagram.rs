//! Declarative diagrams: the project-owned specification, its validation and a layout that
//! no output format owns.
//!
//! A specification describes a flow (architecture, components, process or decision), a
//! timeline or a sequence. [`layout`] places it in an area as a [`Scene`] of named nodes,
//! markers, lines and labels in points. Output formats draw a scene in their own native
//! elements, keep its names as element ids and choose colours and fonts for its tones; this
//! module knows no file format, deck or theme.
mod layout;

pub(crate) use layout::{End, Item, Rect, Run, Side, Tone, layout};

use crate::spec_fields::{identifier, text};
use serde_json::Value;
use std::collections::HashSet;

const FORMAT_VERSION: u64 = 1;
const MAX_NODES: usize = 30;
const MAX_EDGES: usize = 60;
const MAX_EVENTS: usize = 10;
const MAX_PARTICIPANTS: usize = 8;
const MAX_MESSAGES: usize = 14;

/// The outline a node is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NodeShape {
    Box,
    Rounded,
    Ellipse,
    Decision,
}

impl NodeShape {
    /// The part of `rect` that holds text: an ellipse or a decision diamond has less room.
    pub(crate) fn text_area(self, rect: Rect) -> Rect {
        let scale = match self {
            NodeShape::Decision => 0.5,
            NodeShape::Ellipse => 0.7,
            _ => 1.0,
        };
        Rect {
            width: rect.width * scale,
            height: rect.height * scale,
            ..rect
        }
    }
}

pub(crate) struct Node {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
}

pub(crate) struct Edge {
    pub id: Option<String>,
    pub from: String,
    pub to: String,
    pub label: String,
    pub dashed: bool,
}

pub(crate) struct Event {
    pub id: String,
    pub when: String,
    pub label: String,
}

pub(crate) enum Diagram {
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
        return Err(format!("diagram {key} exceeds {max}; split the diagram"));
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
            let shape = match n.get("shape").map(Value::as_str) {
                None | Some(Some("box")) => NodeShape::Box,
                Some(Some("rounded")) => NodeShape::Rounded,
                Some(Some("ellipse")) => NodeShape::Ellipse,
                Some(Some("decision")) => NodeShape::Decision,
                Some(_) => {
                    return Err(format!(
                        "{id}: shape must be box, rounded, ellipse or decision"
                    ));
                }
            };
            Ok(Node {
                label: text(n, "label")?.to_owned(),
                id,
                shape,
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

/// Validate a diagram specification. It stands alone in a `.json` file or inline in another
/// specification; an optional `formatVersion` must be 1.
pub(crate) fn parse(value: &Value) -> Result<Diagram, String> {
    if !value.is_object() {
        return Err("diagram must be an object or a path to a .json file".into());
    }
    if let Some(version) = value.get("formatVersion")
        && version.as_u64() != Some(FORMAT_VERSION)
    {
        return Err(format!("diagram formatVersion must be {FORMAT_VERSION}"));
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

#[cfg(test)]
mod tests;
