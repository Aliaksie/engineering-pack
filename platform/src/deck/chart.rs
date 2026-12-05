use super::{escape, workbook};
use std::fmt::Write;

pub(super) fn validate(table: &[Vec<String>]) -> Result<(), String> {
    let Some(header) = table.first() else {
        return Err("chart needs a CSV header".into());
    };
    if table.len() > 1_048_576 || header.len() > 16_384 {
        return Err("chart exceeds worksheet dimensions".into());
    }
    if table.len() < 2
        || header.len() < 2
        || header.iter().any(|s| s.trim().is_empty())
        || table[1..].iter().any(|row| {
            row.len() != header.len()
                || row[0].trim().is_empty()
                || row[1..]
                    .iter()
                    .any(|s| !s.trim().parse::<f64>().is_ok_and(f64::is_finite))
        })
    {
        return Err("chart needs labeled categories and finite numeric series".into());
    }
    Ok(())
}

pub(super) fn preview(table: &[Vec<String>], theme: &str) -> String {
    let rows = &table[1..];
    let cols = &table[0][1..];
    let mut low = 0f64;
    let mut high = 0f64;
    for value in rows.iter().flat_map(|row| &row[1..]) {
        let n = value.trim().parse().unwrap();
        low = low.min(n);
        high = high.max(n);
    }
    // Normalize before subtracting so opposite extremes cannot overflow.
    let scale = low.abs().max(high).max(f64::MIN_POSITIVE);
    let span = (high / scale - low / scale).max(f64::EPSILON);
    let x = |n: f64| 300. + 400. * (n / scale - low / scale) / span;
    let zero = x(0.);
    let height = 32 * rows.len() * cols.len() + 12;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" role=\"img\" aria-label=\"{}\" viewBox=\"0 0 840 {height}\"><title>{}</title>",
        escape(&table[0].join(", ")),
        escape(
            &table
                .iter()
                .map(|r| r.join(": "))
                .collect::<Vec<_>>()
                .join("; ")
        )
    );
    let mut y = 8;
    for row in rows {
        for (series, value) in cols.iter().zip(&row[1..]) {
            let end = x(value.trim().parse().unwrap());
            write!(svg,"<text x=\"0\" y=\"{}\" font-size=\"14\">{} · {}</text><rect x=\"{}\" y=\"{y}\" width=\"{}\" height=\"18\" fill=\"#{theme}\"/><text x=\"710\" y=\"{}\" font-size=\"14\">{}</text>",y+15,escape(&row[0]),escape(series),end.min(zero),(end-zero).abs(),y+15,escape(value)).unwrap();
            y += 32;
        }
    }
    svg.push_str("</svg>");
    svg
}

pub(super) fn part(table: &[Vec<String>], theme: &str) -> String {
    let mut xml = String::from(
        r#"<c:chartSpace xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><c:chart><c:plotArea><c:layout/><c:barChart><c:barDir val="bar"/><c:grouping val="clustered"/>"#,
    );
    for (i, label) in table[0][1..].iter().enumerate() {
        let column = workbook::column(i + 1);
        write!(
            xml,
            r#"<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:tx><c:strRef><c:f>Sheet1!${column}$1</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>{}</c:v></c:pt></c:strCache></c:strRef></c:tx>"#,
            escape(label)
        )
        .unwrap();
        if i == 0 {
            write!(
                xml,
                r#"<c:spPr><a:solidFill><a:srgbClr val="{theme}"/></a:solidFill></c:spPr>"#
            )
            .unwrap();
        }
        for (tag, kind, col) in [("cat", "str", 0), ("val", "num", i + 1)] {
            let col_name = workbook::column(col);
            let end = table.len();
            write!(
                xml,
                "<c:{tag}><c:{kind}Ref><c:f>Sheet1!${col_name}$2:${col_name}${end}</c:f><c:{kind}Cache><c:ptCount val=\"{}\"/>",
                table.len() - 1
            )
            .unwrap();
            for (j, row) in table[1..].iter().enumerate() {
                write!(
                    xml,
                    "<c:pt idx=\"{j}\"><c:v>{}</c:v></c:pt>",
                    if col == 0 {
                        escape(&row[col])
                    } else {
                        row[col].trim().to_owned()
                    }
                )
                .unwrap();
            }
            write!(xml, "</c:{kind}Cache></c:{kind}Ref></c:{tag}>").unwrap();
        }
        xml.push_str("</c:ser>");
    }
    xml.push_str(r#"<c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:axPos val="l"/><c:crossAx val="2"/><c:crosses val="autoZero"/></c:catAx><c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:axPos val="b"/><c:majorGridlines/><c:crossAx val="1"/><c:crosses val="autoZero"/></c:valAx></c:plotArea><c:legend><c:legendPos val="b"/><c:layout/></c:legend><c:plotVisOnly val="1"/></c:chart><c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#);
    xml
}
