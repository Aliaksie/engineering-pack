use super::{Slide, chart, escape, workbook, zip};
use std::fmt::Write;

const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS: &str = r#"xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;
const GROUP: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;
const COLORS: &str = r#"<p:clrMap accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" bg1="lt1" bg2="lt2" tx1="dk1" tx2="dk2" hlink="hlink" folHlink="folHlink"/>"#;
const MAP: &str = "<p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>";

fn relationships(items: &[(&str, String)]) -> String {
    let mut xml = String::from(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
    );
    for (i, (kind, target)) in items.iter().enumerate() {
        write!(
            xml,
            r#"<Relationship Id="rId{}" Type="{REL}/{kind}" Target="{target}"/>"#,
            i + 1
        )
        .unwrap();
    }
    xml.push_str("</Relationships>");
    xml
}

fn theme(accent: &str) -> String {
    let mut xml = String::from(
        r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Craft"><a:themeElements><a:clrScheme name="Craft">"#,
    );
    for (name, color) in [
        ("dk1", "142536"),
        ("lt1", "FFFFFF"),
        ("dk2", "344454"),
        ("lt2", "EEF2F4"),
        ("accent1", accent),
        ("accent2", "B74E20"),
        ("accent3", "20806A"),
        ("accent4", "855BA2"),
        ("accent5", "BD8616"),
        ("accent6", "577FA0"),
        ("hlink", "124A99"),
        ("folHlink", "704C85"),
    ] {
        write!(xml, r#"<a:{name}><a:srgbClr val="{color}"/></a:{name}>"#).unwrap();
    }
    xml.push_str("</a:clrScheme><a:fontScheme name=\"Craft\">");
    for font in ["majorFont", "minorFont"] {
        write!(xml,r#"<a:{font}><a:latin typeface="Arial"/><a:ea typeface=""/><a:cs typeface=""/></a:{font}>"#).unwrap();
    }
    xml.push_str("</a:fontScheme><a:fmtScheme name=\"Craft\">");
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    for (tag, style) in [
        ("fillStyleLst", fill.to_owned()),
        ("lnStyleLst", format!(r#"<a:ln w="12700">{fill}</a:ln>"#)),
        (
            "effectStyleLst",
            "<a:effectStyle><a:effectLst/></a:effectStyle>".into(),
        ),
        ("bgFillStyleLst", fill.into()),
    ] {
        write!(xml, "<a:{tag}>{}</a:{tag}>", style.repeat(3)).unwrap();
    }
    xml.push_str("</a:fmtScheme></a:themeElements></a:theme>");
    xml
}

fn shape(
    id: usize,
    lines: &[String],
    bounds: [u32; 4],
    size: u16,
    color: &str,
    placeholder: &str,
) -> String {
    let [x, y, w, h] = bounds;
    let mut xml = format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="Text {id}"/><p:cNvSpPr txBox="1"/><p:nvPr>{placeholder}</p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap="square"><a:normAutofit/></a:bodyPr><a:lstStyle/>"#
    );
    for line in lines.iter().flat_map(|line| line.split('\n')) {
        write!(xml,r#"<a:p><a:r><a:rPr lang="en-US" sz="{size}"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill></a:rPr><a:t>{}</a:t></a:r></a:p>"#,escape(line)).unwrap();
    }
    if lines.is_empty() {
        xml.push_str("<a:p/>");
    }
    xml.push_str("</p:txBody></p:sp>");
    xml
}

fn table_shape(rows: &[Vec<String>], top: u32, accent: &str) -> String {
    let width = 11_000_000;
    let height = (6_500_000 - top).min(500_000u32.saturating_mul(rows.len() as u32));
    let column_width = width / rows[0].len();
    let row_height = height as usize / rows.len();
    let mut xml = format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="5" name="Data table"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="580000" y="{top}"/><a:ext cx="{width}" cy="{height}"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr firstRow="1"/><a:tblGrid>"#
    );
    for _ in &rows[0] {
        write!(xml, r#"<a:gridCol w="{column_width}"/>"#).unwrap();
    }
    xml.push_str("</a:tblGrid>");
    for (index, row) in rows.iter().enumerate() {
        let (fill, ink) = if index == 0 {
            (accent, "FFFFFF")
        } else {
            ("EEF2F4", "142536")
        };
        write!(xml, r#"<a:tr h="{row_height}">"#).unwrap();
        for cell in row {
            write!(xml, r#"<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p><a:r><a:rPr sz="1800"><a:solidFill><a:srgbClr val="{ink}"/></a:solidFill></a:rPr><a:t>{}</a:t></a:r></a:p></a:txBody><a:tcPr><a:solidFill><a:srgbClr val="{fill}"/></a:solidFill></a:tcPr></a:tc>"#, escape(cell)).unwrap();
        }
        xml.push_str("</a:tr>");
    }
    xml.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
    xml
}

fn slide_part(slide: &Slide, accent: &str) -> String {
    let opening = slide.layout == "title" && slide.table.is_empty();
    let y = if opening { 1900000 } else { 320000 };
    let mut shapes = shape(
        2,
        std::slice::from_ref(&slide.title),
        [580000, y, 11000000, 1350000],
        if opening { 4400 } else { 3400 },
        accent,
        "",
    );
    let body = &slide.body;
    if slide.layout == "comparison" && body.len() >= 2 && slide.table.is_empty() {
        let mid = body.len().div_ceil(2);
        for (i, lines) in [&body[..mid], &body[mid..]].iter().enumerate() {
            shapes += &shape(
                3 + i,
                lines,
                [580000 + i as u32 * 5560000, 2000000, 5300000, 4100000],
                2500,
                "142536",
                "",
            );
        }
    } else if !body.is_empty() {
        let top = if opening { 3400000 } else { 1740000 };
        let height = if !slide.table.is_empty() {
            950000
        } else {
            6400000 - top
        };
        shapes += &shape(
            3,
            body,
            [580000, top, 11000000, height],
            if slide.layout == "decision" {
                3000
            } else {
                2300
            },
            "142536",
            "",
        );
    }
    if slide.layout == "chart" {
        let top = if body.is_empty() { 1650000 } else { 2750000 };
        shapes += &format!(
            r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="5" name="Chart"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="580000" y="{top}"/><a:ext cx="11000000" cy="{}"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId3"/></a:graphicData></a:graphic></p:graphicFrame>"#,
            6500000 - top
        );
    }
    if slide.layout != "chart" && !slide.table.is_empty() {
        let top = if body.is_empty() {
            1_650_000
        } else {
            2_750_000
        };
        shapes += &table_shape(&slide.table, top, accent);
    }
    format!("<p:sld {NS}><p:cSld><p:spTree>{GROUP}{shapes}</p:spTree></p:cSld>{MAP}</p:sld>")
}

struct Package {
    files: Vec<(String, Vec<u8>)>,
    types: String,
}
impl Package {
    fn add(&mut self, path: &str, data: String) {
        self.files.push((path.to_owned(), data.into_bytes()));
    }
    fn part(&mut self, path: &str, kind: &str, data: String) {
        write!(self.types,r#"<Override PartName="/{path}" ContentType="application/vnd.openxmlformats-officedocument.{kind}+xml"/>"#).unwrap();
        self.add(path, data);
    }
}

pub(super) fn build(title: &str, slides: &[Slide], accent: &str) -> Result<Vec<u8>, String> {
    let mut pkg = Package {
        files: Vec::new(),
        types: String::from(
            r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#,
        ),
    };
    pkg.add(
        "_rels/.rels",
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="ppt/presentation.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties" Target="docProps/core.xml"/></Relationships>"#.into(),
    );
    pkg.types.push_str(r#"<Override PartName="/docProps/core.xml" ContentType="application/vnd.openxmlformats-package.core-properties+xml"/>"#);
    pkg.add("docProps/core.xml", format!(r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title></cp:coreProperties>"#,escape(title)));
    pkg.part("ppt/theme/theme1.xml", "theme", theme(accent));
    let tree = format!("<p:cSld><p:spTree>{GROUP}</p:spTree></p:cSld>");
    pkg.part("ppt/slideMasters/slideMaster1.xml","presentationml.slideMaster",format!(r#"<p:sldMaster {NS}>{tree}{COLORS}<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#));
    pkg.add(
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        relationships(&[
            ("slideLayout", "../slideLayouts/slideLayout1.xml".into()),
            ("theme", "../theme/theme1.xml".into()),
        ]),
    );
    pkg.part(
        "ppt/slideLayouts/slideLayout1.xml",
        "presentationml.slideLayout",
        format!(r#"<p:sldLayout {NS} type="blank" preserve="1">{tree}{MAP}</p:sldLayout>"#),
    );
    pkg.add(
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        relationships(&[("slideMaster", "../slideMasters/slideMaster1.xml".into())]),
    );
    let placeholder = r#"<p:ph type="body" idx="1"/>"#;
    let notes_body = |notes: &[String]| {
        shape(
            2,
            notes,
            [450000, 3300000, 5900000, 4500000],
            1200,
            "142536",
            placeholder,
        )
    };
    pkg.part("ppt/notesMasters/notesMaster1.xml","presentationml.notesMaster",format!("<p:notesMaster {NS}><p:cSld><p:spTree>{GROUP}{}</p:spTree></p:cSld>{COLORS}</p:notesMaster>",notes_body(&[])));
    pkg.add(
        "ppt/notesMasters/_rels/notesMaster1.xml.rels",
        relationships(&[("theme", "../theme/theme1.xml".into())]),
    );
    let mut pres_rels = vec![
        ("slideMaster", "slideMasters/slideMaster1.xml".into()),
        ("notesMaster", "notesMasters/notesMaster1.xml".into()),
    ];
    let mut ids = String::new();
    for (i, slide) in slides.iter().enumerate() {
        let n = i + 1;
        write!(ids, r#"<p:sldId id="{}" r:id="rId{}"/>"#, 256 + i, 3 + i).unwrap();
        pres_rels.push(("slide", format!("slides/slide{n}.xml")));
        let mut rels = vec![
            ("slideLayout", "../slideLayouts/slideLayout1.xml".into()),
            ("notesSlide", format!("../notesSlides/notesSlide{n}.xml")),
        ];
        if slide.layout == "chart" {
            pkg.part(
                &format!("ppt/charts/chart{n}.xml"),
                "drawingml.chart",
                chart::part(&slide.table, accent),
            );
            let workbook_name = format!("chart{n}.xlsx");
            let path = format!("ppt/embeddings/{workbook_name}");
            write!(pkg.types, r#"<Override PartName="/{path}" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"/>"#).unwrap();
            pkg.files.push((path, workbook::build(&slide.table)?));
            pkg.add(
                &format!("ppt/charts/_rels/chart{n}.xml.rels"),
                relationships(&[("package", format!("../embeddings/{workbook_name}"))]),
            );
            rels.push(("chart", format!("../charts/chart{n}.xml")));
        }
        pkg.part(
            &format!("ppt/slides/slide{n}.xml"),
            "presentationml.slide",
            slide_part(slide, accent),
        );
        pkg.add(
            &format!("ppt/slides/_rels/slide{n}.xml.rels"),
            relationships(&rels),
        );
        pkg.part(
            &format!("ppt/notesSlides/notesSlide{n}.xml"),
            "presentationml.notesSlide",
            format!(
                "<p:notes {NS}><p:cSld><p:spTree>{GROUP}{}</p:spTree></p:cSld>{MAP}</p:notes>",
                notes_body(std::slice::from_ref(&slide.notes))
            ),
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
        "presentationml.presProps",
        format!("<p:presentationPr {NS}/>"),
    );
    pres_rels.push(("presProps", "presProps.xml".into()));
    pkg.add("ppt/_rels/presentation.xml.rels", relationships(&pres_rels));
    pkg.part("ppt/presentation.xml","presentationml.presentation.main",format!(r#"<p:presentation {NS}><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:notesMasterIdLst><p:notesMasterId r:id="rId2"/></p:notesMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#));
    pkg.types.push_str("</Types>");
    pkg.files
        .push(("[Content_Types].xml".into(), pkg.types.into_bytes()));

    zip::archive(pkg.files)
}
