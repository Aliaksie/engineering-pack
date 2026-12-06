use super::*;
use std::collections::BTreeMap;
use std::io::{Cursor, Read};

fn color(rgb: &str) -> Color {
    Color::new(rgb).unwrap()
}

fn paragraph(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        size: 2000,
        bold: false,
        color: color("142536"),
        font: Font::Body,
        bullet: true,
        align: Align::Left,
    }
}

fn frame(x: i64, y: i64, width: i64, height: i64) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

fn node(name: &str, x: i64, geometry: Geometry) -> Element {
    Element::Shape(Shape {
        name: name.into(),
        frame: frame(x, 3_000_000, 2_000_000, 800_000),
        geometry,
        paragraphs: vec![paragraph(name)],
        fill: Some(color("EEF2F4")),
        line: Some(color("235374")),
    })
}

pub(crate) fn sample() -> Presentation {
    let theme = Theme {
        dark: color("142536"),
        light: color("FFFFFF"),
        dark2: color("344454"),
        light2: color("EEF2F4"),
        accents: ["235374", "B74E20", "20806A", "855BA2", "BD8616", "577FA0"].map(color),
        heading_font: "Georgia".into(),
        body_font: "Arial".into(),
    };
    let chart = Chart {
        name: "chart:targets".into(),
        frame: frame(500_000, 1_500_000, 11_000_000, 5_000_000),
        kind: ChartKind::Column,
        category_title: "Operating system".into(),
        categories: vec![
            "Linux".into(),
            "macOS & <BSD>".into(),
            "=cmd|' /C calc'!A0".into(),
        ],
        series: vec![
            Series {
                name: "Targets".into(),
                values: vec![2.0, 1.0, 1.0],
            },
            Series {
                name: "Planned".into(),
                values: vec![2.5, -1.25, 0.0],
            },
        ],
        colors: vec![color("235374"), color("B74E20")],
    };
    Presentation {
        title: "Ünïcode & <deck>".into(),
        theme,
        slides: vec![
            Slide {
                name: "opening".into(),
                elements: vec![Element::Text(TextBox {
                    name: "title".into(),
                    frame: frame(500_000, 500_000, 11_000_000, 1_000_000),
                    paragraphs: vec![paragraph("Ελληνικά, 日本語, emoji 🚀\nsecond line")],
                })],
                notes: vec!["Notes with \u{1} control".into(), "Sources:".into()],
            },
            Slide {
                name: "data".into(),
                elements: vec![Element::Chart(chart.clone())],
                notes: vec![],
            },
            Slide {
                name: "table".into(),
                elements: vec![Element::Table(Table {
                    name: "table:data".into(),
                    frame: frame(500_000, 1_500_000, 11_000_000, 2_000_000),
                    rows: vec![
                        vec!["A".into(), "B".into()],
                        vec!["1".into(), "x & y".into()],
                    ],
                    size: 1600,
                    header_fill: color("235374"),
                    header_ink: color("FFFFFF"),
                    body_fill: color("EEF2F4"),
                    body_ink: color("142536"),
                })],
                notes: vec![],
            },
            Slide {
                name: "diagram".into(),
                elements: vec![
                    node("node:a", 500_000, Geometry::RoundedRectangle),
                    node("node:b", 5_000_000, Geometry::Ellipse),
                    node("node:c", 9_000_000, Geometry::Diamond),
                    Element::Connector(Connector {
                        name: "edge:a-b".into(),
                        from: End::Shape {
                            name: "node:a".into(),
                            side: Side::Right,
                        },
                        to: End::Shape {
                            name: "node:b".into(),
                            side: Side::Left,
                        },
                        color: color("344454"),
                        width: 19_050,
                        dashed: false,
                        arrow: true,
                    }),
                    Element::Connector(Connector {
                        name: "edge:c-b".into(),
                        from: End::Shape {
                            name: "node:c".into(),
                            side: Side::Left,
                        },
                        to: End::Shape {
                            name: "node:b".into(),
                            side: Side::Right,
                        },
                        color: color("344454"),
                        width: 19_050,
                        dashed: true,
                        arrow: true,
                    }),
                    Element::Connector(Connector {
                        name: "line".into(),
                        from: End::Point {
                            x: 600_000,
                            y: 6_000_000,
                        },
                        to: End::Point {
                            x: 100_000,
                            y: 5_000_000,
                        },
                        color: color("344454"),
                        width: 12_700,
                        dashed: false,
                        arrow: false,
                    }),
                ],
                notes: vec![],
            },
        ],
    }
}

fn unzip(bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut file = archive.by_index(i).unwrap();
            let mut data = Vec::new();
            file.read_to_end(&mut data).unwrap();
            (file.name().unwrap().to_string(), data)
        })
        .collect()
}

fn text(parts: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(parts[name].clone()).unwrap()
}

#[test]
fn equal_models_write_equal_bytes() {
    assert_eq!(write(&sample()).unwrap(), write(&sample()).unwrap());
}

#[test]
fn every_relationship_resolves_to_a_typed_part() {
    let parts = unzip(&write(&sample()).unwrap());
    let types = text(&parts, "[Content_Types].xml");
    for (name, data) in &parts {
        let Some(rels) = name.strip_suffix(".rels") else {
            let extension = name.rsplit('.').next().unwrap();
            assert!(
                types.contains(&format!("PartName=\"/{name}\""))
                    || types.contains(&format!("Extension=\"{extension}\"")),
                "untyped part {name}"
            );
            continue;
        };
        let source = rels.replace("_rels/", "");
        let base = source.rsplit_once('/').map_or("", |(dir, _)| dir);
        let xml = String::from_utf8(data.clone()).unwrap();
        for target in xml
            .split("Target=\"")
            .skip(1)
            .map(|t| t.split('"').next().unwrap())
        {
            let mut path: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
            for part in target.split('/') {
                if part == ".." {
                    path.pop();
                } else {
                    path.push(part);
                }
            }
            assert!(
                parts.contains_key(&path.join("/")),
                "{name} points at missing {target}"
            );
        }
    }
}

#[test]
fn chart_workbook_holds_the_chart_data() {
    let parts = unzip(&write(&sample()).unwrap());
    let chart = text(&parts, "ppt/charts/chart1.xml");
    assert!(chart.contains("<c:v>macOS &amp; &lt;BSD&gt;</c:v>"));
    assert!(chart.contains("<c:v>-1.25</c:v>"));
    assert!(chart.contains("<c:f>Sheet1!$C$2:$C$4</c:f>"));
    let book = unzip(&parts["ppt/embeddings/Microsoft_Excel_Worksheet1.xlsx"]);
    let strings = text(&book, "xl/sharedStrings.xml");
    let sheet = text(&book, "xl/worksheets/sheet1.xml");
    for label in [
        "Operating system",
        "Targets",
        "Planned",
        "Linux",
        "macOS &amp; &lt;BSD&gt;",
    ] {
        assert!(strings.contains(label), "workbook lacks {label}");
    }
    // A formula-like category stays text in the workbook.
    assert!(strings.contains("=cmd|' /C calc'!A0"));
    assert!(!sheet.contains("<f>"));
    assert!(sheet.contains("<v>-1.25</v>"));
}

#[test]
fn slides_and_elements_keep_their_names_and_connections() {
    let parts = unzip(&write(&sample()).unwrap());
    let opening = text(&parts, "ppt/slides/slide1.xml");
    assert!(opening.contains(r#"<p:cSld name="opening">"#));
    assert!(opening.contains("日本語, emoji 🚀</a:t></a:r><a:br>"));
    let diagram = text(&parts, "ppt/slides/slide4.xml");
    assert!(diagram.contains(r#"name="node:a""#));
    // Rounded rectangle right side is site 3, ellipse left side is site 2.
    assert!(diagram.contains(r#"<a:stCxn id="2" idx="3"/><a:endCxn id="3" idx="2"/>"#));
    assert!(diagram.contains(r#"<a:stCxn id="4" idx="1"/><a:endCxn id="3" idx="6"/>"#));
    assert!(diagram.contains(r#"<a:xfrm flipH="1" flipV="1"><a:off x="100000" y="5000000"/>"#));
    let notes = text(&parts, "ppt/notesSlides/notesSlide1.xml");
    assert!(notes.contains("Notes with  control") && !notes.contains('\u{1}'));
    let theme = text(&parts, "ppt/theme/theme1.xml");
    assert!(theme.contains(r#"<a:majorFont><a:latin typeface="Georgia"/>"#));
}

#[test]
fn invalid_models_are_rejected() {
    type Change = fn(&mut Presentation);
    let cases: [(&str, Change); 6] = [
        ("outside the slide", |p| {
            let Element::Text(t) = &mut p.slides[0].elements[0] else {
                unreachable!()
            };
            t.frame.width = SLIDE_WIDTH;
        }),
        ("unknown shape", |p| {
            let Element::Connector(c) = &mut p.slides[3].elements[3] else {
                unreachable!()
            };
            c.to = End::Shape {
                name: "missing".into(),
                side: Side::Top,
            };
        }),
        ("finite value", |p| {
            let Element::Chart(c) = &mut p.slides[1].elements[0] else {
                unreachable!()
            };
            c.series[0].values[0] = f64::NAN;
        }),
        ("duplicate slide", |p| p.slides[1].name = "opening".into()),
        ("unique and nonempty", |p| {
            let copy = p.slides[3].elements[0].clone();
            p.slides[3].elements.push(copy);
        }),
        ("theme font", |p| p.theme.body_font = "Bad\nFont".into()),
    ];
    for (expected, change) in cases {
        let mut p = sample();
        change(&mut p);
        let error = write(&p).unwrap_err();
        assert!(error.contains(expected), "{expected}: {error}");
    }
    assert!(Color::new("12345G").is_err() && Color::new("#a1b2c3").unwrap().rgb() == "A1B2C3");
}

/// Writes the sample for Office validation: `PPTX_SAMPLE=/path/sample.pptx cargo test -p
/// craft-pptx -- --ignored`.
#[test]
#[ignore = "writes a file for external validation"]
fn write_sample_for_office_validation() {
    let path = std::env::var("PPTX_SAMPLE").expect("PPTX_SAMPLE names the output file");
    std::fs::write(path, write(&sample()).unwrap()).unwrap();
}
