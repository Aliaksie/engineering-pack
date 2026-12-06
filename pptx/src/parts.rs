use crate::slide::{GROUP, paragraphs};
use crate::xml::{DECLARATION, NS, escape};
use crate::{Align, Font, Paragraph, Theme};
use std::fmt::Write;

const COLOR_MAP: &str = r#"<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/>"#;

pub(crate) fn theme(theme: &Theme) -> String {
    let mut xml = format!(
        r#"{DECLARATION}<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Presentation"><a:themeElements><a:clrScheme name="Presentation">"#
    );
    let mut colors = vec![
        ("dk1", &theme.dark),
        ("lt1", &theme.light),
        ("dk2", &theme.dark2),
        ("lt2", &theme.light2),
    ];
    let names = [
        "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    ];
    colors.extend(names.iter().copied().zip(&theme.accents));
    colors.extend([("hlink", &theme.accents[0]), ("folHlink", &theme.dark2)]);
    for (name, color) in colors {
        write!(
            xml,
            r#"<a:{name}><a:srgbClr val="{}"/></a:{name}>"#,
            color.rgb()
        )
        .unwrap();
    }
    xml.push_str(r#"</a:clrScheme><a:fontScheme name="Presentation">"#);
    for (tag, face) in [
        ("majorFont", &theme.heading_font),
        ("minorFont", &theme.body_font),
    ] {
        write!(
            xml,
            r#"<a:{tag}><a:latin typeface="{}"/><a:ea typeface=""/><a:cs typeface=""/></a:{tag}>"#,
            escape(face)
        )
        .unwrap();
    }
    xml.push_str(r#"</a:fontScheme><a:fmtScheme name="Presentation">"#);
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    for (tag, style) in [
        ("fillStyleLst", fill.to_owned()),
        ("lnStyleLst", format!(r#"<a:ln w="12700">{fill}</a:ln>"#)),
        (
            "effectStyleLst",
            "<a:effectStyle><a:effectLst/></a:effectStyle>".to_owned(),
        ),
        ("bgFillStyleLst", fill.to_owned()),
    ] {
        write!(xml, "<a:{tag}>{}</a:{tag}>", style.repeat(3)).unwrap();
    }
    xml.push_str(
        "</a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>",
    );
    xml
}

pub(crate) fn master() -> String {
    format!(
        r#"{DECLARATION}<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>{GROUP}</p:spTree></p:cSld>{COLOR_MAP}<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr><a:latin typeface="+mj-lt"/></a:defRPr></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr><a:defRPr><a:latin typeface="+mn-lt"/></a:defRPr></a:lvl1pPr></p:bodyStyle><p:otherStyle><a:lvl1pPr><a:defRPr><a:latin typeface="+mn-lt"/></a:defRPr></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>"#
    )
}

pub(crate) fn layout() -> String {
    format!(
        r#"{DECLARATION}<p:sldLayout {NS} type="blank" preserve="1"><p:cSld name="Blank"><p:spTree>{GROUP}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#
    )
}

fn notes_body(notes: &[Paragraph]) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="Notes Placeholder"/><p:cNvSpPr><a:spLocks noGrp="1"/></p:cNvSpPr><p:nvPr><p:ph type="body" idx="1"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="685800" y="4400550"/><a:ext cx="5486400" cy="3600450"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/>{}</p:txBody></p:sp>"#,
        paragraphs(notes)
    )
}

pub(crate) fn notes_master() -> String {
    format!(
        r#"{DECLARATION}<p:notesMaster {NS}><p:cSld><p:spTree>{GROUP}{}</p:spTree></p:cSld>{COLOR_MAP}</p:notesMaster>"#,
        notes_body(&[])
    )
}

pub(crate) fn notes(notes: &[String], ink: &crate::Color) -> String {
    let notes: Vec<Paragraph> = notes
        .iter()
        .map(|text| Paragraph {
            text: text.clone(),
            size: 1200,
            bold: false,
            color: ink.clone(),
            font: Font::Body,
            bullet: false,
            align: Align::Left,
        })
        .collect();
    format!(
        r#"{DECLARATION}<p:notes {NS}><p:cSld><p:spTree>{GROUP}{}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"#,
        notes_body(&notes)
    )
}

pub(crate) fn presentation(slides: usize) -> String {
    let mut ids = String::new();
    for i in 0..slides {
        write!(ids, r#"<p:sldId id="{}" r:id="rId{}"/>"#, 256 + i, 3 + i).unwrap();
    }
    format!(
        r#"{DECLARATION}<p:presentation {NS} saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:notesMasterIdLst><p:notesMasterId r:id="rId2"/></p:notesMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="{}" cy="{}"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#,
        crate::SLIDE_WIDTH,
        crate::SLIDE_HEIGHT
    )
}

pub(crate) fn properties(title: &str) -> String {
    format!(
        r#"{DECLARATION}<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>{}</dc:title></cp:coreProperties>"#,
        escape(title)
    )
}

pub(crate) fn presentation_properties() -> String {
    format!(r#"{DECLARATION}<p:presentationPr {NS}/>"#)
}

pub(crate) fn table_styles() -> String {
    format!(
        r#"{DECLARATION}<a:tblStyleLst xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" def="{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}"/>"#
    )
}
