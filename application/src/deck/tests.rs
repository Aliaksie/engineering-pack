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
    let elements =
        diagram::elements(&crate::diagram::parse(&source).unwrap(), &mut canvas).unwrap();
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

#[test]
fn input_paths_stay_inside_the_deck_without_links() {
    let root = workspace("paths");
    let folder = root.join("deck");
    fs::create_dir_all(folder.join("data")).unwrap();
    fs::write(folder.join("data/a.csv"), "x,y\n1,2").unwrap();
    fs::write(root.join("outside.csv"), "x,y\n1,2").unwrap();
    assert!(input(&folder, "data/a.csv").is_ok());
    assert!(input(&folder, "./data/a.csv").is_ok());
    for path in [
        "../outside.csv",
        "/outside.csv",
        "data\\a.csv",
        "C:data/a.csv",
        "data/a.csv:stream",
        "data/../data/a.csv",
    ] {
        let error = input(&folder, path).err().unwrap_or_default();
        assert!(error.contains("invalid input path"), "{path}: {error}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(root.join("outside.csv"), folder.join("linked.csv")).unwrap();
        symlink(folder.join("data"), folder.join("linked")).unwrap();
        for path in ["linked.csv", "linked/a.csv"] {
            let error = input(&folder, path).err().unwrap_or_default();
            assert!(error.contains("symlink"), "{path}: {error}");
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn deck_names_avoid_names_windows_reserves() {
    for name in ["pilot", "q3-review", "v1.2", "console", "com10", "lpt"] {
        assert!(valid_deck_name(name), "{name}");
    }
    for name in [
        "",
        ".",
        "..",
        ".hidden",
        "pilot.",
        "CON",
        "nul",
        "Aux.notes",
        "com1",
        "LPT9",
        "a/b",
        "a b",
    ] {
        assert!(!valid_deck_name(name), "{name}");
    }
    assert!(
        build(Path::new("/nonexistent"), "con")
            .err()
            .unwrap()
            .contains("Windows")
    );
}

#[test]
fn theme_fonts_are_plain_names() {
    let dir = Path::new("/nonexistent");
    let deck = |font: &str| json!({"theme":{"accent":"235374","fonts":{"body":font}}});
    assert_eq!(
        theme(&deck("Noto Sans CJK JP"), dir).unwrap().body_font,
        "Noto Sans CJK JP"
    );
    assert_eq!(
        theme(&deck("Segoe UI-Semibold_2.0"), dir)
            .unwrap()
            .body_font,
        "Segoe UI-Semibold_2.0"
    );
    for font in ["Arial;}body{color:red", "Arial\"", "Arial</style>"] {
        assert!(theme(&deck(font), dir).is_err(), "{font}");
    }
}

#[test]
fn unknown_fields_and_long_tables_are_reported() {
    let root = workspace("fields");
    let folder = root.join(".craft/decks/pilot");
    fs::create_dir_all(&folder).unwrap();
    let rows: String = (0..MAX_TABLE_ROWS)
        .map(|i| format!("\nitem {i},{i}"))
        .collect();
    fs::write(folder.join("table.csv"), format!("Item,Value{rows}")).unwrap();
    let deck = json!({"version":1,"title":"Review","audience":"Team","purpose":"Decide","subtitle":"x",
        "slides":[{"id":"compare","layout":"comparison","title":"Options","data":"table.csv",
                   "speakernotes":"lost","chart":"line"}]});
    fs::write(folder.join("deck.json"), deck.to_string()).unwrap();
    let report = build(&root, "pilot").unwrap();
    for expected in [
        "deck.json: unknown field subtitle is ignored",
        "slide compare: unknown field speakernotes is ignored",
        "slide compare: chart applies only to a chart slide and is ignored",
    ] {
        assert!(
            report.warnings.iter().any(|w| w == expected),
            "{expected}: {:?}",
            report.warnings
        );
    }
    let preview = fs::read_to_string(folder.join("build/preview.html")).unwrap();
    assert!(preview.contains("unknown field speakernotes"));
    fs::write(
        folder.join("table.csv"),
        format!("Item,Value{rows}\nextra,1"),
    )
    .unwrap();
    let error = build(&root, "pilot").err().unwrap();
    assert!(error.contains("at most 12 rows"), "{error}");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn an_overflowing_table_gives_one_warning() {
    let root = workspace("table-overflow");
    let folder = root.join(".craft/decks/pilot");
    fs::create_dir_all(&folder).unwrap();
    let long = "a very long cell that cannot fit ".repeat(12);
    let rows: String = (0..MAX_TABLE_ROWS)
        .map(|_| format!("\n{long},{long}"))
        .collect();
    fs::write(folder.join("table.csv"), format!("Item,Value{rows}")).unwrap();
    let deck = json!({"version":1,"title":"Review","audience":"Team","purpose":"Decide",
        "slides":[{"id":"compare","layout":"comparison","title":"Options","data":"table.csv"}]});
    fs::write(folder.join("deck.json"), deck.to_string()).unwrap();
    let report = build(&root, "pilot").unwrap();
    let table: Vec<_> = report
        .warnings
        .iter()
        .filter(|w| w.contains("table text"))
        .collect();
    assert_eq!(table.len(), 1, "{:?}", report.warnings);
    assert!(
        table[0].contains("row 2 column 1 and 23 more cells"),
        "{}",
        table[0]
    );
    fs::remove_dir_all(root).unwrap();
}
