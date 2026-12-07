use crate::xml::{DECLARATION, NS, escape};
use crate::{
    Align, Connector, Element, End, Font, Frame, Geometry, Paragraph, Shape, Side, Slide, Table,
    TextBox,
};
use std::collections::HashMap;
use std::fmt::Write;

pub(crate) const GROUP: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;

fn xfrm(frame: &Frame) -> String {
    format!(
        r#"<a:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm>"#,
        frame.x, frame.y, frame.width, frame.height
    )
}

fn run_properties(p: &Paragraph) -> String {
    let face = match p.font {
        Font::Heading => "mj",
        Font::Body => "mn",
    };
    format!(
        r#"<a:rPr lang="en-US" sz="{}" b="{}" dirty="0"><a:solidFill><a:srgbClr val="{}"/></a:solidFill><a:latin typeface="+{face}-lt"/><a:ea typeface="+{face}-ea"/><a:cs typeface="+{face}-cs"/></a:rPr>"#,
        p.size,
        u8::from(p.bold),
        p.color.rgb()
    )
}

pub(crate) fn paragraphs(items: &[Paragraph]) -> String {
    let mut xml = String::new();
    for p in items {
        let align = match p.align {
            Align::Left => "l",
            Align::Center => "ctr",
        };
        if p.bullet {
            write!(xml, r#"<a:p><a:pPr marL="342900" indent="-342900" algn="{align}"><a:spcBef><a:spcPts val="600"/></a:spcBef><a:buFont typeface="Arial"/><a:buChar char="•"/></a:pPr>"#).unwrap();
        } else {
            write!(xml, r#"<a:p><a:pPr algn="{align}"><a:buNone/></a:pPr>"#).unwrap();
        }
        let props = run_properties(p);
        for (i, line) in p.text.split('\n').enumerate() {
            if i > 0 {
                write!(xml, "<a:br>{props}</a:br>").unwrap();
            }
            write!(xml, "<a:r>{props}<a:t>{}</a:t></a:r>", escape(line)).unwrap();
        }
        write!(
            xml,
            "<a:endParaRPr lang=\"en-US\" sz=\"{}\" dirty=\"0\"/></a:p>",
            p.size
        )
        .unwrap();
    }
    if items.is_empty() {
        xml.push_str("<a:p><a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p>");
    }
    xml
}

fn text_box(id: usize, e: &TextBox) -> String {
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap="square" lIns="91440" tIns="45720" rIns="91440" bIns="45720" anchor="t"><a:normAutofit/></a:bodyPr><a:lstStyle/>{}</p:txBody></p:sp>"#,
        escape(&e.name),
        xfrm(&e.frame),
        paragraphs(&e.paragraphs)
    )
}

fn geometry(g: Geometry) -> &'static str {
    match g {
        Geometry::Rectangle => "rect",
        Geometry::RoundedRectangle => "roundRect",
        Geometry::Ellipse => "ellipse",
        Geometry::Diamond => "diamond",
    }
}

fn shape(id: usize, e: &Shape) -> String {
    let fill = e.fill.as_ref().map_or("<a:noFill/>".to_owned(), |c| {
        format!(
            r#"<a:solidFill><a:srgbClr val="{}"/></a:solidFill>"#,
            c.rgb()
        )
    });
    let line = e
        .line
        .as_ref()
        .map_or("<a:ln><a:noFill/></a:ln>".to_owned(), |c| {
            format!(
                r#"<a:ln w="15875"><a:solidFill><a:srgbClr val="{}"/></a:solidFill></a:ln>"#,
                c.rgb()
            )
        });
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="{}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst="{}"><a:avLst/></a:prstGeom>{fill}{line}</p:spPr><p:txBody><a:bodyPr wrap="square" lIns="45720" tIns="45720" rIns="45720" bIns="45720" anchor="ctr"><a:normAutofit/></a:bodyPr><a:lstStyle/>{}</p:txBody></p:sp>"#,
        escape(&e.name),
        xfrm(&e.frame),
        geometry(e.geometry),
        paragraphs(&e.paragraphs)
    )
}

/// Connection site index in the preset geometry and its position on the frame.
fn site(shape: &Shape, side: Side) -> (usize, i64, i64) {
    let f = &shape.frame;
    let (x, y) = match side {
        Side::Top => (f.x + f.width / 2, f.y),
        Side::Left => (f.x, f.y + f.height / 2),
        Side::Bottom => (f.x + f.width / 2, f.y + f.height),
        Side::Right => (f.x + f.width, f.y + f.height / 2),
    };
    let index = match side {
        Side::Top => 0,
        Side::Left => 1,
        Side::Bottom => 2,
        Side::Right => 3,
    };
    // An ellipse has eight sites, counter-clockwise from the top.
    let index = if shape.geometry == Geometry::Ellipse {
        index * 2
    } else {
        index
    };
    (index, x, y)
}

fn connector(id: usize, e: &Connector, shapes: &HashMap<&str, (usize, &Shape)>) -> String {
    let resolve = |end: &End| match end {
        End::Shape { name, side } => {
            let (shape_id, shape) = shapes[name.as_str()];
            let (index, x, y) = site(shape, *side);
            (Some((shape_id, index)), x, y)
        }
        End::Point { x, y } => (None, *x, *y),
    };
    let (start, x1, y1) = resolve(&e.from);
    let (end, x2, y2) = resolve(&e.to);
    let mut links = String::new();
    if let Some((shape, index)) = start {
        write!(links, r#"<a:stCxn id="{shape}" idx="{index}"/>"#).unwrap();
    }
    if let Some((shape, index)) = end {
        write!(links, r#"<a:endCxn id="{shape}" idx="{index}"/>"#).unwrap();
    }
    let flips = format!(
        "{}{}",
        if x2 < x1 { r#" flipH="1""# } else { "" },
        if y2 < y1 { r#" flipV="1""# } else { "" }
    );
    let dash = if e.dashed {
        r#"<a:prstDash val="dash"/>"#
    } else {
        ""
    };
    let arrow = if e.arrow {
        r#"<a:tailEnd type="triangle" w="med" len="med"/>"#
    } else {
        ""
    };
    format!(
        r#"<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="{id}" name="{}"/><p:cNvCxnSpPr>{links}</p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm{flips}><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></a:xfrm><a:prstGeom prst="straightConnector1"><a:avLst/></a:prstGeom><a:ln w="{}"><a:solidFill><a:srgbClr val="{}"/></a:solidFill>{dash}{arrow}</a:ln></p:spPr></p:cxnSp>"#,
        escape(&e.name),
        x1.min(x2),
        y1.min(y2),
        (x2 - x1).abs(),
        (y2 - y1).abs(),
        e.width,
        e.color.rgb()
    )
}

fn table(id: usize, e: &Table) -> String {
    let columns = e.rows[0].len() as i64;
    let column_width = e.frame.width / columns;
    let row_height = e.frame.height / e.rows.len() as i64;
    let mut xml = format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{id}" name="{}"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp="1"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table"><a:tbl><a:tblPr firstRow="1" bandRow="1"/><a:tblGrid>"#,
        escape(&e.name),
        e.frame.x,
        e.frame.y,
        column_width * columns,
        row_height * e.rows.len() as i64
    );
    for _ in 0..columns {
        write!(xml, r#"<a:gridCol w="{column_width}"/>"#).unwrap();
    }
    xml.push_str("</a:tblGrid>");
    for (index, row) in e.rows.iter().enumerate() {
        let (fill, ink) = if index == 0 {
            (&e.header_fill, &e.header_ink)
        } else {
            (&e.body_fill, &e.body_ink)
        };
        write!(xml, r#"<a:tr h="{row_height}">"#).unwrap();
        for cell in row {
            let p = Paragraph {
                text: cell.clone(),
                size: e.size,
                bold: index == 0,
                color: ink.clone(),
                font: Font::Body,
                bullet: false,
                align: Align::Left,
            };
            write!(
                xml,
                r#"<a:tc><a:txBody><a:bodyPr/><a:lstStyle/>{}</a:txBody><a:tcPr marL="91440" marR="91440" marT="45720" marB="45720"><a:solidFill><a:srgbClr val="{}"/></a:solidFill></a:tcPr></a:tc>"#,
                paragraphs(std::slice::from_ref(&p)),
                fill.rgb()
            )
            .unwrap();
        }
        xml.push_str("</a:tr>");
    }
    xml.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
    xml
}

fn chart_frame(id: usize, name: &str, frame: &Frame, rel: usize) -> String {
    format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="{id}" name="{}"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x="{}" y="{}"/><a:ext cx="{}" cy="{}"/></p:xfrm><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/chart"><c:chart xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" r:id="rId{rel}"/></a:graphicData></a:graphic></p:graphicFrame>"#,
        escape(name),
        frame.x,
        frame.y,
        frame.width,
        frame.height
    )
}

/// The slide part. Chart `n` on the slide uses relationship `rId{first_chart_rel + n}`.
pub(crate) fn part(slide: &Slide, first_chart_rel: usize) -> String {
    let shapes: HashMap<&str, (usize, &Shape)> = slide
        .elements
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match e {
            Element::Shape(s) => Some((s.name.as_str(), (i + 2, s))),
            _ => None,
        })
        .collect();
    let mut tree = String::new();
    let mut charts = 0;
    for (i, element) in slide.elements.iter().enumerate() {
        let id = i + 2;
        tree.push_str(&match element {
            Element::Text(e) => text_box(id, e),
            Element::Shape(e) => shape(id, e),
            Element::Connector(e) => connector(id, e, &shapes),
            Element::Table(e) => table(id, e),
            Element::Chart(e) => {
                charts += 1;
                chart_frame(id, &e.name, &e.frame, first_chart_rel + charts - 1)
            }
        });
    }
    format!(
        r#"{DECLARATION}<p:sld {NS}><p:cSld name="{}"><p:spTree>{GROUP}{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#,
        escape(&slide.name)
    )
}
