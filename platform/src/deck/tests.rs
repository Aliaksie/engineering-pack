use super::*;

#[test]
fn renders_every_chart_series_and_escapes_authored_text() {
    let table = [
        ["Group", "Gain", "Loss"],
        ["A&B", "8", "-3"],
        ["B", "0", "4"],
    ]
    .map(|row| row.map(str::to_owned).to_vec())
    .to_vec();
    let slide = Slide {
        title: "Change <review>".into(),
        layout: "chart".into(),
        body: vec![],
        table,
        notes: "Source: <ledger>".into(),
    };
    let chart = chart::part(&slide.table, "235374");
    assert_eq!(chart.matches("<c:ser>").count(), 2);
    assert!(chart.contains("<c:v>-3</c:v>") && chart.contains("<c:v>A&amp;B</c:v>"));
    let (archive, preview) = render("Analysis", &[slide], "235374").unwrap();
    let html = String::from_utf8(preview).unwrap();
    assert_eq!(html.matches("<rect ").count(), 4);
    assert!(html.contains("Change &lt;review&gt;") && html.contains("Source: &lt;ledger&gt;"));
    assert!(
        archive
            .windows(chart.len())
            .any(|part| part == chart.as_bytes())
    );
}

#[test]
fn comparison_data_uses_editable_table_cells() {
    let slide = Slide {
        layout: "comparison".into(),
        title: "Runtime ownership".into(),
        body: vec!["The project keeps one owner per concern.".into()],
        table: vec![
            vec!["Concern".into(), "Owner".into()],
            vec!["Decisions".into(), "Engine".into()],
        ],
        notes: String::new(),
    };
    let (pptx, preview) = render("Ownership", &[slide], "235374").unwrap();
    let xml = String::from_utf8_lossy(&pptx);
    assert_eq!(xml.matches("<a:tc>").count(), 4);
    assert!(xml.contains("<a:t>Engine</a:t>"));
    assert!(
        String::from_utf8(preview)
            .unwrap()
            .contains("<td>Engine</td>")
    );
}

#[test]
fn presentation_package_includes_required_presentation_properties() {
    let slide = Slide {
        layout: "title".into(),
        title: "Opening".into(),
        body: vec![],
        table: vec![],
        notes: String::new(),
    };
    let (pptx, _) = render("Example", &[slide], "235374").unwrap();
    let xml = String::from_utf8_lossy(&pptx);
    assert!(xml.contains("<p:presentationPr "));
    assert!(xml.contains(
        r#"Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps" Target="presProps.xml""#
    ));
    assert!(xml.contains(
        r#"PartName="/ppt/presProps.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presProps+xml""#
    ));
}
