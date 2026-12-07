use std::fmt::Write;

pub(crate) const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
pub(crate) const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
pub(crate) const DECLARATION: &str =
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// Escape text for XML content or attributes, dropping characters XML 1.0 cannot carry.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}') => {}
            c => out.push(c),
        }
    }
    out
}

/// A relationships part; entry `i` gets the id `rId{i+1}`.
pub(crate) fn relationships(items: &[(&str, String)]) -> String {
    let mut xml = format!(
        r#"{DECLARATION}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#
    );
    for (i, (kind, target)) in items.iter().enumerate() {
        let kind = if kind.starts_with("http") {
            (*kind).to_owned()
        } else {
            format!("{REL}/{kind}")
        };
        write!(
            xml,
            r#"<Relationship Id="rId{}" Type="{kind}" Target="{}"/>"#,
            i + 1,
            escape(target)
        )
        .unwrap();
    }
    xml.push_str("</Relationships>");
    xml
}

#[cfg(test)]
mod tests {
    #[test]
    fn escape_drops_invalid_characters() {
        assert_eq!(
            super::escape("a<b>&\"c\u{1}\u{fffe}\td"),
            "a&lt;b&gt;&amp;&quot;c\td"
        );
    }
}
