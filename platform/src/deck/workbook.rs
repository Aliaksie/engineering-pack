use super::{escape, zip};
use std::fmt::Write;

const SHEET_NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

pub(super) fn column(index: usize) -> String {
    let mut n = index + 1;
    let mut chars = Vec::new();
    while n > 0 {
        n -= 1;
        chars.push(char::from(b'A' + (n % 26) as u8));
        n /= 26;
    }
    chars.into_iter().rev().collect()
}

fn worksheet(table: &[Vec<String>]) -> String {
    let mut xml = format!(r#"<worksheet xmlns="{SHEET_NS}"><sheetData>"#);
    for (i, row) in table.iter().enumerate() {
        let n = i + 1;
        write!(xml, r#"<row r="{n}">"#).unwrap();
        for (j, value) in row.iter().enumerate() {
            let col = column(j);
            if i == 0 || j == 0 {
                write!(
                    xml,
                    r#"<c r="{col}{n}" t="inlineStr"><is><t xml:space="preserve">{}</t></is></c>"#,
                    escape(value)
                )
                .unwrap();
            } else {
                write!(xml, r#"<c r="{col}{n}"><v>{}</v></c>"#, value.trim()).unwrap();
            }
        }
        xml.push_str("</row>");
    }
    xml.push_str("</sheetData></worksheet>");
    xml
}

fn relationship(kind: &str, target: &str) -> String {
    format!(
        r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/{kind}" Target="{target}"/></Relationships>"#
    )
}

pub(super) fn build(table: &[Vec<String>]) -> Result<Vec<u8>, String> {
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#;
    let book = format!(
        r#"<workbook xmlns="{SHEET_NS}" xmlns:r="{REL}"><sheets><sheet name="Sheet1" sheetId="1" r:id="rId1"/></sheets></workbook>"#
    );
    zip::archive(vec![
        ("[Content_Types].xml".into(), types.as_bytes().into()),
        (
            "_rels/.rels".into(),
            relationship("officeDocument", "xl/workbook.xml").into_bytes(),
        ),
        ("xl/workbook.xml".into(), book.into_bytes()),
        (
            "xl/_rels/workbook.xml.rels".into(),
            relationship("worksheet", "worksheets/sheet1.xml").into_bytes(),
        ),
        (
            "xl/worksheets/sheet1.xml".into(),
            worksheet(table).into_bytes(),
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worksheet_matches_cached_chart_ranges_beyond_z() {
        let mut header = vec!["Revenue"; 27];
        header[26] = " A<B ";
        let mut data = vec![" -4.25 "; 27];
        data[0] = "=A&B";
        let table = [header, data].map(|row| row.into_iter().map(str::to_owned).collect());
        let sheet = worksheet(&table);
        let chart = crate::deck::chart::part(&table, "123456");
        assert!(
            sheet.contains(r#"<c r="AA1" t="inlineStr"><is><t xml:space="preserve"> A&lt;B </t>"#)
        );
        assert!(sheet.contains(r#"<c r="AA2"><v>-4.25</v></c>"#));
        assert!(chart.contains("<c:f>Sheet1!$AA$1</c:f>"));
        assert!(chart.contains("<c:f>Sheet1!$AA$2:$AA$2</c:f>"));
        assert!(chart.contains("<c:v>=A&amp;B</c:v>"));
    }
}
