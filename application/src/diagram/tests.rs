use super::layout::Scene;
use super::*;
use serde_json::json;

fn names(scene: &Scene) -> Vec<&str> {
    scene.items.iter().map(Item::name).collect()
}

fn inside(rect: &Rect, width: f64, height: f64) -> bool {
    rect.x >= 0.0
        && rect.y >= 0.0
        && rect.x + rect.width <= width + 1e-6
        && rect.y + rect.height <= height + 1e-6
}

#[test]
fn a_diagram_file_lays_out_without_a_deck() {
    let source: Value = serde_json::from_str(include_str!(
        "../../../.craft/decks/runtime-ownership/diagrams/runtime.json"
    ))
    .unwrap();
    let diagram = parse(&source).unwrap();
    let scene = layout(&diagram, 860.0, 340.0).unwrap();
    assert!(scene.warnings.is_empty(), "{:?}", scene.warnings);
    let names = names(&scene);
    for name in [
        "node:host",
        "node:pptx",
        "edge:host->launcher",
        "edge:host->launcher:label",
    ] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    let mut nodes = Vec::new();
    for item in &scene.items {
        match item {
            Item::Node { rect, .. } => {
                assert!(inside(rect, 860.0, 340.0), "{rect:?}");
                nodes.push(*rect);
            }
            Item::Line { from, to, .. } => {
                for end in [from, to] {
                    let End::Item { name, .. } = end else {
                        panic!("flow lines attach to nodes")
                    };
                    assert!(names.contains(&name.as_str()), "{name}");
                }
            }
            _ => {}
        }
    }
    for (i, a) in nodes.iter().enumerate() {
        for b in &nodes[i + 1..] {
            let apart = a.x + a.width <= b.x
                || b.x + b.width <= a.x
                || a.y + a.height <= b.y
                || b.y + b.height <= a.y;
            assert!(apart, "{a:?} overlaps {b:?}");
        }
    }
    let again = layout(&parse(&source).unwrap(), 860.0, 340.0).unwrap();
    assert_eq!(format!("{:?}", scene.items), format!("{:?}", again.items));
}

#[test]
fn timelines_and_sequences_keep_their_ids_inside_the_area() {
    let timeline = parse(&json!({"kind":"timeline","events":[
        {"id":"pilot","when":"May","label":"Pilot"},{"id":"launch","when":"July","label":"Launch"}]}))
    .unwrap();
    let scene = layout(&timeline, 800.0, 300.0).unwrap();
    assert_eq!(
        names(&scene),
        [
            "timeline:axis",
            "event:pilot",
            "event:pilot:label",
            "event:launch",
            "event:launch:label"
        ]
    );
    let sequence = parse(&json!({"kind":"sequence",
        "participants":[{"id":"host","label":"Host"},{"id":"craft","label":"craft"}],
        "messages":[{"from":"host","to":"craft","label":"payload"},{"from":"craft","to":"host","style":"dashed"}]}))
    .unwrap();
    let scene = layout(&sequence, 800.0, 300.0).unwrap();
    assert_eq!(
        names(&scene),
        [
            "participant:host",
            "participant:craft",
            "lifeline:host",
            "lifeline:craft",
            "message:1",
            "message:1:label",
            "message:2"
        ]
    );
    for item in &scene.items {
        if let Item::Node { rect, .. } | Item::Label { rect, .. } | Item::Marker { rect, .. } = item
        {
            assert!(inside(rect, 800.0, 300.0), "{}: {rect:?}", item.name());
        }
    }
}

#[test]
fn rejects_invalid_specifications() {
    let node = json!({"id":"a","label":"A"});
    for (source, message) in [
        (json!([]), "must be an object"),
        (
            json!({"formatVersion":2,"kind":"flow","nodes":[node],"edges":[]}),
            "formatVersion",
        ),
        (json!({"kind":"chart"}), "unknown diagram kind"),
        (
            json!({"kind":"flow","nodes":[node, node],"edges":[]}),
            "duplicate",
        ),
        (
            json!({"kind":"flow","nodes":[node],"edges":[{"from":"a","to":"b"}]}),
            "unknown id b",
        ),
        (
            json!({"kind":"flow","nodes":[{"id":"a","label":"A","shape":"star"}],"edges":[]}),
            "shape",
        ),
    ] {
        let error = parse(&source).err().unwrap_or_default();
        assert!(error.contains(message), "{source}: {error}");
    }
    assert!(parse(&json!({"formatVersion":1,"kind":"flow","nodes":[node],"edges":[]})).is_ok());
}

/// `layout-rs` asserts on some graph shapes; generated flows with labels, cycles, parallel
/// edges and isolated nodes must all lay out every node.
#[test]
fn generated_flows_place_every_node() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move |bound: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % bound as u64) as usize
    };
    for round in 0..400 {
        let count = 1 + next(30);
        let nodes: Vec<Value> = (0..count)
            .map(|i| json!({"id": format!("n{i}"), "label": format!("Node {i}")}))
            .collect();
        let edges: Vec<Value> = (0..next(61))
            .filter_map(|_| {
                let (a, b) = (next(count), next(count));
                (a != b).then(|| {
                    let label = if next(3) == 0 { "flows" } else { "" };
                    json!({"from": format!("n{a}"), "to": format!("n{b}"), "label": label})
                })
            })
            .collect();
        let direction = if round % 2 == 0 { "right" } else { "down" };
        let source = json!({"kind":"flow","direction":direction,"nodes":nodes,"edges":edges});
        let scene = layout(&parse(&source).unwrap(), 860.0, 340.0)
            .unwrap_or_else(|e| panic!("round {round}: {e}"));
        let placed = scene
            .items
            .iter()
            .filter(|item| matches!(item, Item::Node { .. }))
            .count();
        assert_eq!(placed, count, "round {round}");
    }
}

/// The layout serves every output format, so it must not name one.
#[test]
fn diagram_layout_knows_no_output_format() {
    for source in [include_str!("../diagram.rs"), include_str!("layout.rs")] {
        for format in ["pptx", "deck::", "powerpoint", "PowerPoint"] {
            assert!(!source.contains(format), "{format}");
        }
    }
}
