use crate::xml::{DECLARATION, escape};
use crate::{Chart, ChartKind};
use rust_xlsxwriter::{DocProperties, ExcelDateTime, Workbook, worksheet_range_absolute};
use std::fmt::Write;

const SHEET: &str = "Sheet1";

fn range(first_row: u32, col: u16, last_row: u32) -> String {
    escape(&worksheet_range_absolute(
        SHEET, first_row, col, last_row, col,
    ))
}

/// The workbook PowerPoint opens from Edit Data: a header row, then one row per category.
pub(crate) fn workbook(chart: &Chart) -> Result<Vec<u8>, String> {
    let fail = |e: rust_xlsxwriter::XlsxError| format!("{} workbook: {e}", chart.name);
    let mut book = Workbook::new();
    // A fixed creation time keeps rebuilt archives identical.
    let created = ExcelDateTime::from_ymd(2000, 1, 1).map_err(fail)?;
    book.set_properties(&DocProperties::new().set_creation_datetime(&created));
    let sheet = book.add_worksheet();
    sheet.set_name(SHEET).map_err(fail)?;
    sheet
        .write_string(0, 0, &chart.category_title)
        .map_err(fail)?;
    for (col, series) in chart.series.iter().enumerate() {
        sheet
            .write_string(0, col as u16 + 1, &series.name)
            .map_err(fail)?;
    }
    for (row, category) in chart.categories.iter().enumerate() {
        let row = row as u32 + 1;
        sheet.write_string(row, 0, category).map_err(fail)?;
        for (col, series) in chart.series.iter().enumerate() {
            sheet
                .write_number(row, col as u16 + 1, series.values[row as usize - 1])
                .map_err(fail)?;
        }
    }
    book.save_to_buffer().map_err(fail)
}

const LABELS: &str = r#"<c:dLbls><c:showLegendKey val="0"/><c:showVal val="1"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="0"/><c:showBubbleSize val="0"/></c:dLbls>"#;

/// The chart part. Its cached values match the embedded workbook cell for cell.
pub(crate) fn part(chart: &Chart) -> String {
    let rows = chart.categories.len() as u32;
    let mut xml = format!(
        r#"{DECLARATION}<c:chartSpace xmlns:c="http://schemas.openxmlformats.org/drawingml/2006/chart" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><c:roundedCorners val="0"/><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/>"#
    );
    xml.push_str(match chart.kind {
        ChartKind::Bar => r#"<c:barChart><c:barDir val="bar"/><c:grouping val="clustered"/><c:varyColors val="0"/>"#,
        ChartKind::Column => r#"<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/>"#,
        ChartKind::Line => r#"<c:lineChart><c:grouping val="standard"/><c:varyColors val="0"/>"#,
    });
    for (i, series) in chart.series.iter().enumerate() {
        let color = chart.colors[i % chart.colors.len()].rgb();
        let col = i as u16 + 1;
        write!(
            xml,
            r#"<c:ser><c:idx val="{i}"/><c:order val="{i}"/><c:tx><c:strRef><c:f>{}</c:f><c:strCache><c:ptCount val="1"/><c:pt idx="0"><c:v>{}</c:v></c:pt></c:strCache></c:strRef></c:tx>"#,
            range(0, col, 0),
            escape(&series.name)
        )
        .unwrap();
        if chart.kind == ChartKind::Line {
            write!(xml, r#"<c:spPr><a:ln w="28575" cap="rnd"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill></a:ln></c:spPr><c:marker><c:symbol val="circle"/><c:size val="6"/><c:spPr><a:solidFill><a:srgbClr val="{color}"/></a:solidFill></c:spPr></c:marker>"#).unwrap();
        } else {
            write!(xml, r#"<c:spPr><a:solidFill><a:srgbClr val="{color}"/></a:solidFill></c:spPr><c:invertIfNegative val="0"/>"#).unwrap();
        }
        write!(
            xml,
            r#"<c:cat><c:strRef><c:f>{}</c:f><c:strCache><c:ptCount val="{rows}"/>"#,
            range(1, 0, rows)
        )
        .unwrap();
        for (j, category) in chart.categories.iter().enumerate() {
            write!(
                xml,
                r#"<c:pt idx="{j}"><c:v>{}</c:v></c:pt>"#,
                escape(category)
            )
            .unwrap();
        }
        write!(xml, r#"</c:strCache></c:strRef></c:cat><c:val><c:numRef><c:f>{}</c:f><c:numCache><c:formatCode>General</c:formatCode><c:ptCount val="{rows}"/>"#, range(1, col, rows)).unwrap();
        for (j, value) in series.values.iter().enumerate() {
            write!(xml, r#"<c:pt idx="{j}"><c:v>{value}</c:v></c:pt>"#).unwrap();
        }
        xml.push_str("</c:numCache></c:numRef></c:val>");
        if chart.kind == ChartKind::Line {
            xml.push_str(r#"<c:smooth val="0"/>"#);
        }
        xml.push_str("</c:ser>");
    }
    xml.push_str(LABELS);
    // Horizontal bars list categories top-down in data order; the value axis stays below them.
    let (category_side, value_side, order, value_crosses) = match chart.kind {
        ChartKind::Bar => ("l", "b", "maxMin", "max"),
        ChartKind::Column | ChartKind::Line => ("b", "l", "minMax", "autoZero"),
    };
    xml.push_str(match chart.kind {
        ChartKind::Line => {
            r#"<c:marker val="1"/><c:axId val="1001"/><c:axId val="1002"/></c:lineChart>"#
        }
        _ => r#"<c:gapWidth val="80"/><c:axId val="1001"/><c:axId val="1002"/></c:barChart>"#,
    });
    write!(
        xml,
        r#"<c:catAx><c:axId val="1001"/><c:scaling><c:orientation val="{order}"/></c:scaling><c:delete val="0"/><c:axPos val="{category_side}"/><c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="out"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="1002"/><c:crosses val="autoZero"/><c:auto val="1"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/><c:noMultiLvlLbl val="0"/></c:catAx><c:valAx><c:axId val="1002"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="{value_side}"/><c:majorGridlines><c:spPr><a:ln w="6350"><a:solidFill><a:srgbClr val="D9D9D9"/></a:solidFill></a:ln></c:spPr></c:majorGridlines><c:numFmt formatCode="General" sourceLinked="1"/><c:majorTickMark val="out"/><c:minorTickMark val="none"/><c:tickLblPos val="nextTo"/><c:crossAx val="1001"/><c:crosses val="{value_crosses}"/><c:crossBetween val="between"/></c:valAx></c:plotArea>"#
    )
    .unwrap();
    if chart.series.len() > 1 {
        xml.push_str(r#"<c:legend><c:legendPos val="b"/><c:overlay val="0"/></c:legend>"#);
    }
    xml.push_str(r#"<c:plotVisOnly val="1"/><c:dispBlanksAs val="gap"/></c:chart><c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="1400"/></a:pPr><a:endParaRPr lang="en-US"/></a:p></c:txPr><c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"#);
    xml
}
