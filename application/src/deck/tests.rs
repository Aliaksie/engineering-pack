use super::*;
use serde_json::json;

#[test]
fn build_preserves_outputs_when_input_or_destination_fails() {
    let root = std::env::temp_dir().join(format!(
        "craft-deck-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let folder = root.join(".craft/decks/pilot");
    fs::create_dir_all(&folder).unwrap();
    let mut deck = json!({"version":1,"title":"Review","audience":"Team","purpose":"Decide","slides":[{"id":"metrics","layout":"chart","title":"Duration","data":"metrics.csv"}]});
    let save = |spec: &Value| fs::write(folder.join("deck.json"), spec.to_string()).unwrap();
    save(&deck);
    fs::write(folder.join("metrics.csv"), "Category,Hours\nPilot,1.5").unwrap();
    let report = build(&root, "pilot").unwrap();
    assert!(!report.contains("Warning"));
    assert!(!report.contains("CSV data changed"));
    deck["slides"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"id":"opening","layout":"title","title":"Intake"}));
    save(&deck);
    assert!(!build(&root, "pilot").unwrap().contains("CSV data changed"));
    fs::write(folder.join("metrics.csv"), "Category,Hours\nPilot,2").unwrap();
    let report = build(&root, "pilot").unwrap();
    assert!(report.contains("CSV data changed on slides metrics. Review"));
    assert!(!build(&root, "pilot").unwrap().contains("CSV data changed"));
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
            .unwrap_err()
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
    assert!(!build(&root, "pilot").unwrap().contains("Warning"));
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
    ] {
        let mut candidate = valid.clone();
        candidate[field] = invalid;
        assert!(slide(dir, &candidate).is_err(), "{field}");
    }
    assert!(slide(dir, &json!({"layout":"chart","title":"Trend"})).is_err());
}
