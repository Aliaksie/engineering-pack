use crate::xml::{DECLARATION, relationships};
use crate::{Element, Presentation, chart, parts, slide};
use std::fmt::Write as _;
use std::io::{Cursor, Write};
use zip::{CompressionMethod, DateTime, ZipWriter, write::SimpleFileOptions};

const OFFICE: &str = "application/vnd.openxmlformats-officedocument";

struct Package {
    files: Vec<(String, Vec<u8>)>,
    types: String,
}

impl Package {
    fn add(&mut self, path: &str, data: impl Into<Vec<u8>>) {
        self.files.push((path.to_owned(), data.into()));
    }
    fn part(&mut self, path: &str, kind: &str, data: impl Into<Vec<u8>>) {
        write!(
            self.types,
            r#"<Override PartName="/{path}" ContentType="{kind}"/>"#
        )
        .unwrap();
        self.add(path, data);
    }
}

pub(crate) fn write(presentation: &Presentation) -> Result<Vec<u8>, String> {
    let mut pkg = Package {
        files: Vec::new(),
        types: format!(
            r#"{DECLARATION}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="xlsx" ContentType="{OFFICE}.spreadsheetml.sheet"/>"#
        ),
    };
    pkg.add(
        "_rels/.rels",
        relationships(&[
            ("officeDocument", "ppt/presentation.xml".into()),
            (
                "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties",
                "docProps/core.xml".into(),
            ),
        ]),
    );
    pkg.part(
        "docProps/core.xml",
        "application/vnd.openxmlformats-package.core-properties+xml",
        parts::properties(&presentation.title),
    );
    pkg.part(
        "ppt/theme/theme1.xml",
        &format!("{OFFICE}.theme+xml"),
        parts::theme(&presentation.theme),
    );
    pkg.part(
        "ppt/slideMasters/slideMaster1.xml",
        &format!("{OFFICE}.presentationml.slideMaster+xml"),
        parts::master(),
    );
    pkg.add(
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        relationships(&[
            ("slideLayout", "../slideLayouts/slideLayout1.xml".into()),
            ("theme", "../theme/theme1.xml".into()),
        ]),
    );
    pkg.part(
        "ppt/slideLayouts/slideLayout1.xml",
        &format!("{OFFICE}.presentationml.slideLayout+xml"),
        parts::layout(),
    );
    pkg.add(
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        relationships(&[("slideMaster", "../slideMasters/slideMaster1.xml".into())]),
    );
    // PowerPoint itself gives the notes master a theme part of its own.
    pkg.part(
        "ppt/theme/theme2.xml",
        &format!("{OFFICE}.theme+xml"),
        parts::theme(&presentation.theme),
    );
    pkg.part(
        "ppt/notesMasters/notesMaster1.xml",
        &format!("{OFFICE}.presentationml.notesMaster+xml"),
        parts::notes_master(),
    );
    pkg.add(
        "ppt/notesMasters/_rels/notesMaster1.xml.rels",
        relationships(&[("theme", "../theme/theme2.xml".into())]),
    );
    let mut presentation_rels = vec![
        ("slideMaster", "slideMasters/slideMaster1.xml".to_owned()),
        ("notesMaster", "notesMasters/notesMaster1.xml".to_owned()),
    ];
    let mut chart_number = 0;
    for (i, slide) in presentation.slides.iter().enumerate() {
        let n = i + 1;
        presentation_rels.push(("slide", format!("slides/slide{n}.xml")));
        let mut rels = vec![
            ("slideLayout", "../slideLayouts/slideLayout1.xml".to_owned()),
            ("notesSlide", format!("../notesSlides/notesSlide{n}.xml")),
        ];
        for element in &slide.elements {
            let Element::Chart(c) = element else { continue };
            chart_number += 1;
            let workbook = format!("../embeddings/Microsoft_Excel_Worksheet{chart_number}.xlsx");
            pkg.part(
                &format!("ppt/charts/chart{chart_number}.xml"),
                &format!("{OFFICE}.drawingml.chart+xml"),
                chart::part(c),
            );
            pkg.add(
                &format!("ppt/charts/_rels/chart{chart_number}.xml.rels"),
                relationships(&[("package", workbook)]),
            );
            pkg.add(
                &format!("ppt/embeddings/Microsoft_Excel_Worksheet{chart_number}.xlsx"),
                chart::workbook(c)?,
            );
            rels.push(("chart", format!("../charts/chart{chart_number}.xml")));
        }
        pkg.part(
            &format!("ppt/slides/slide{n}.xml"),
            &format!("{OFFICE}.presentationml.slide+xml"),
            slide::part(slide, 3),
        );
        pkg.add(
            &format!("ppt/slides/_rels/slide{n}.xml.rels"),
            relationships(&rels),
        );
        pkg.part(
            &format!("ppt/notesSlides/notesSlide{n}.xml"),
            &format!("{OFFICE}.presentationml.notesSlide+xml"),
            parts::notes(&slide.notes, &presentation.theme.dark),
        );
        pkg.add(
            &format!("ppt/notesSlides/_rels/notesSlide{n}.xml.rels"),
            relationships(&[
                ("notesMaster", "../notesMasters/notesMaster1.xml".into()),
                ("slide", format!("../slides/slide{n}.xml")),
            ]),
        );
    }
    pkg.part(
        "ppt/presProps.xml",
        &format!("{OFFICE}.presentationml.presProps+xml"),
        parts::presentation_properties(),
    );
    pkg.part(
        "ppt/tableStyles.xml",
        &format!("{OFFICE}.presentationml.tableStyles+xml"),
        parts::table_styles(),
    );
    presentation_rels.push(("presProps", "presProps.xml".into()));
    presentation_rels.push(("tableStyles", "tableStyles.xml".into()));
    pkg.add(
        "ppt/_rels/presentation.xml.rels",
        relationships(&presentation_rels),
    );
    pkg.part(
        "ppt/presentation.xml",
        &format!("{OFFICE}.presentationml.presentation.main+xml"),
        parts::presentation(presentation.slides.len()),
    );
    pkg.types.push_str("</Types>");
    let types = std::mem::take(&mut pkg.types);
    pkg.files
        .insert(0, ("[Content_Types].xml".into(), types.into_bytes()));
    archive(pkg.files)
}

/// Deflated entries with a fixed timestamp, in part order, so equal input gives equal bytes.
fn archive(files: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    let fail = |e: &dyn std::fmt::Display| format!("presentation archive: {e}");
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(name, options).map_err(|e| fail(&e))?;
        zip.write_all(&data).map_err(|e| fail(&e))?;
    }
    Ok(zip.finish().map_err(|e| fail(&e))?.into_inner())
}
