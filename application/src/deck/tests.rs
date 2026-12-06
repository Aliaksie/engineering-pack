use super::*;
use serde_json::json;

fn workspace(label: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "craft-deck-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn build_preserves_outputs_when_input_or_destination_fails() {
    let root = workspace("outputs");
    let folder = root.join(".craft/decks/pilot");
    fs::create_dir_all(&folder).unwrap();
    let mut deck = json!({"version":1,"title":"Review","audience":"Team","purpose":"Decide","slides":[{"id":"metrics","layout":"chart","title":"Duration","data":"metrics.csv"}]});
    let save = |spec: &Value| fs::write(folder.join("deck.json"), spec.to_string()).unwrap();
    save(&deck);
    fs::write(folder.join("metrics.csv"), "Category,Hours\nPilot,1.5").unwrap();
    let report = build(&root, "pilot").unwrap();
    assert!(report.warnings.is_empty() && report.changed.is_empty());
    deck["slides"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"id":"opening","layout":"title","title":"Intake"}));
    save(&deck);
    assert!(build(&root, "pilot").unwrap().changed.is_empty());
    fs::write(folder.join("metrics.csv"), "Category,Hours\nPilot,2").unwrap();
    let report = build(&root, "pilot").unwrap();
    assert_eq!(report.changed, ["metrics"]);
    assert!(report.message.contains("Data changed on slides metrics."));
    assert!(build(&root, "pilot").unwrap().changed.is_empty());
    let state = folder.join("build/csv-digests.json");
    let original_state = fs::read(&state).unwrap();
    let pptx = folder.join("build/pilot.pptx");
    let preview = folder.join("build/preview.html");
    let original = fs::read(&pptx).unwrap();
    let original_preview = fs::read(&preview).unwrap();
    fs::write(folder.join("metrics.csv"), "Category,Hours\nPilot,NaN").unwrap();
    assert!(build(&root, "pilot").is_err());
    assert_eq!(fs::read(&pptx).unwrap(), original);
    assert_eq!(fs::read(&preview).unwrap(), original_preview);
    deck["slides"][1]["data"] = json!("../metrics.csv");
    save(&deck);
    assert!(
        build(&root, "pilot")
            .err()
            .unwrap()
            .contains("invalid input path")
    );
    deck["slides"] = json!([{"id":"decision","title":"Proceed","layout":"decision"}]);
    save(&deck);
    fs::remove_file(&preview).unwrap();
    fs::create_dir(&preview).unwrap();
    assert!(build(&root, "pilot").is_err());
    assert_eq!(fs::read(&pptx).unwrap(), original);
    assert_eq!(fs::read(state).unwrap(), original_state);
    fs::remove_dir(&preview).unwrap();
    assert!(build(&root, "pilot").unwrap().warnings.is_empty());
    assert_ne!(fs::read(pptx).unwrap(), original);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn rejects_invalid_slide_fields() {
    let dir = Path::new(".");
    let valid = json!({"title":"Choice", "layout":"decision"});
    for (field, invalid) in [
        ("layout", json!("unknown")),
        ("title", json!(" ")),
        ("body", json!([123])),
        ("speakerNotes", json!(false)),
        ("sources", json!("report")),
        ("data", json!("/outside.csv")),
        ("chart", json!("pie")),
        ("diagram", json!({"kind":"flow","nodes":[]})),
        ("dependsOn", json!("opening")),
    ] {
        let mut candidate = valid.clone();
        candidate[field] = invalid;
        assert!(slide(dir, &candidate).is_err(), "{field}");
    }
    assert!(slide(dir, &json!({"layout":"chart","title":"Trend"})).is_err());
    assert!(slide(dir, &json!({"layout":"diagram","title":"Flow"})).is_err());
    let flow = |nodes: Value, edges: Value| json!({"layout":"diagram","title":"Flow","diagram":{"kind":"flow","nodes":nodes,"edges":edges}});
    let pair = json!([{"id":"a","label":"A"},{"id":"b","label":"B"}]);
    for (nodes, edges) in [
        (pair.clone(), json!([{"from":"a","to":"missing"}])),
        (pair.clone(), json!([{"from":"a","to":"a"}])),
        (
            json!([{"id":"a","label":"A"},{"id":"a","label":"B"}]),
            json!([]),
        ),
        (json!([{"id":"bad id","label":"A"}]), json!([])),
        (json!([{"id":"a","label":"A","shape":"star"}]), json!([])),
        (pair.clone(), json!([{"from":"a","to":"b","style":"wavy"}])),
    ] {
        assert!(slide(dir, &flow(nodes, edges)).is_err());
    }
    assert!(slide(dir, &flow(pair, json!([{"from":"a","to":"b"}]))).is_ok());
}

fn unzip(bytes: &[u8]) -> BTreeMap<String, String> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .filter_map(|i| {
            let mut file = archive.by_index(i).unwrap();
            let name = file.name().unwrap().to_string();
            let mut text = String::new();
            file.read_to_string(&mut text).ok()?;
            Some((name, text))
        })
        .collect()
}

#[test]
fn diagrams_become_named_shapes_with_attached_connectors() {
    let root = workspace("diagram");
    let folder = root.join(".craft/decks/arch");
    fs::create_dir_all(folder.join("diagrams")).unwrap();
    fs::write(
        folder.join("diagrams/runtime.json"),
        json!({"kind":"flow","direction":"down","nodes":[
            {"id":"host","label":"Agent host","shape":"rounded"},
            {"id":"craft","label":"craft hook"},
            {"id":"engine","label":"Engine decisions"},
            {"id":"ok","label":"Allowed?","shape":"decision"}],
          "edges":[{"from":"host","to":"craft","label":"payload"},{"from":"craft","to":"engine"},
            {"from":"engine","to":"ok","style":"dashed"},{"from":"ok","to":"host","label":"response"}]})
        .to_string(),
    )
    .unwrap();
    let deck = json!({"version":1,"title":"Architecture","audience":"Reviewers","purpose":"Explain",
        "theme":{"accent":"335577","palette":["AA3300"],"fonts":{"heading":"Georgia","body":"Verdana"}},
        "slides":[
        {"id":"runtime","layout":"diagram","title":"Hooks run the native runtime","diagram":"diagrams/runtime.json"},
        {"id":"plan","layout":"diagram","title":"Rollout","diagram":{"kind":"timeline","events":[
            {"id":"beta","when":"Q1","label":"Beta"},{"id":"ga","when":"Q2","label":"General availability"}]}},
        {"id":"call","layout":"diagram","title":"A hook call","diagram":{"kind":"sequence",
            "participants":[{"id":"host","label":"Host"},{"id":"craft","label":"craft"}],
            "messages":[{"from":"host","to":"craft","label":"event"},{"from":"craft","to":"host","label":"decision","style":"dashed"}]}},
        {"id":"summary","layout":"takeaway","title":"Summary","body":["One runtime"],"dependsOn":["runtime"]}]});
    fs::write(folder.join("deck.json"), deck.to_string()).unwrap();
    let first = build(&root, "arch").unwrap();
    assert!(first.warnings.is_empty(), "{:?}", first.warnings);
    let pptx = fs::read(folder.join("build/arch.pptx")).unwrap();
    let parts = unzip(&pptx);
    let runtime = &parts["ppt/slides/slide1.xml"];
    for name in [
        "node:host",
        "node:ok",
        "edge:host-&gt;craft",
        "edge:host-&gt;craft:label",
    ] {
        assert!(runtime.contains(&format!(r#"name="{name}""#)), "{name}");
    }
    assert_eq!(runtime.matches("<a:stCxn ").count(), 4);
    assert!(
        runtime.contains(r#"prst="diamond""#) && runtime.contains(r#"<a:prstDash val="dash"/>"#)
    );
    assert!(parts["ppt/slides/slide2.xml"].contains(r#"name="event:ga:label""#));
    assert!(parts["ppt/slides/slide3.xml"].contains(r#"name="lifeline:craft""#));
    assert!(parts["ppt/theme/theme1.xml"].contains(r#"<a:latin typeface="Verdana"/>"#));
    assert!(parts["ppt/theme/theme1.xml"].contains(r#"<a:accent2><a:srgbClr val="AA3300"/>"#));
    let preview = fs::read_to_string(folder.join("build/preview.html")).unwrap();
    assert!(preview.contains("It is not a rendering of the PowerPoint file"));
    assert!(preview.contains("<polygon "));
    // Layout is deterministic, and the diagram file is tracked as slide data.
    assert!(build(&root, "arch").unwrap().changed.is_empty());
    assert_eq!(fs::read(folder.join("build/arch.pptx")).unwrap(), pptx);
    let path = folder.join("diagrams/runtime.json");
    let revised = fs::read_to_string(&path)
        .unwrap()
        .replace("Engine decisions", "Engine");
    fs::write(&path, revised).unwrap();
    let report = build(&root, "arch").unwrap();
    assert_eq!(report.changed, ["runtime"]);
    assert_eq!(report.review, ["summary"]);
    assert!(
        report
            .message
            .contains("Slides that declare a dependency on them: summary.")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn reports_likely_overflow_and_unknown_dependencies() {
    let root = workspace("fit");
    let folder = root.join(".craft/decks/long");
    fs::create_dir_all(&folder).unwrap();
    let long = "A very long statement that keeps going ".repeat(12);
    let mut deck = json!({"version":1,"title":"Fit","audience":"Team","purpose":"Check",
        "slides":[{"id":"one","layout":"takeaway","title":"Too much","body":[long, long, long]}]});
    fs::write(folder.join("deck.json"), deck.to_string()).unwrap();
    let report = build(&root, "long").unwrap();
    assert_eq!(report.warnings.len(), 1);
    assert!(report.warnings[0].starts_with("slide one: body text likely overflows"));
    deck["slides"][0]["dependsOn"] = json!(["missing"]);
    fs::write(folder.join("deck.json"), deck.to_string()).unwrap();
    assert!(
        build(&root, "long")
            .err()
            .unwrap()
            .contains("unknown slide missing")
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn flow_layout_places_cycles_isolated_nodes_and_parallel_edges() {
    let source = json!({"kind":"flow","nodes":[
        {"id":"a","label":"A"},{"id":"b","label":"B"},{"id":"alone","label":"Isolated","shape":"ellipse"}],
      "edges":[{"from":"a","to":"b"},{"from":"b","to":"a"},{"from":"a","to":"b","label":"again"}]});
    let theme = theme(&json!({}), Path::new("/nonexistent")).unwrap();
    let mut warnings = Vec::new();
    let mut canvas = diagram::Canvas {
        slide: "s",
        frame: pptx::Frame {
            x: 600_000,
            y: 1_500_000,
            width: 11_000_000,
            height: 4_700_000,
        },
        theme: &theme,
        warnings: &mut warnings,
    };
    let elements = diagram::elements(&crate::diagram::parse(&source).unwrap(), &mut canvas);
    let names: Vec<&str> = elements.iter().map(pptx::Element::name).collect();
    for name in [
        "node:a",
        "node:b",
        "node:alone",
        "edge:a->b",
        "edge:b->a",
        "edge:a->b#2",
        "edge:a->b#2:label",
    ] {
        assert!(names.contains(&name), "{name} in {names:?}");
    }
    assert!(warnings.is_empty(), "{warnings:?}");
}
