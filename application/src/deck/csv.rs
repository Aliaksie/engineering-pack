pub(super) fn parse(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    let mut quoted = false;
    let mut closed = false;
    while let Some(c) = chars.next() {
        if quoted {
            if c != '"' {
                cell.push(c);
            } else if chars.next_if_eq(&'"').is_some() {
                cell.push('"');
            } else {
                quoted = false;
                closed = true;
            }
            continue;
        }
        match c {
            ',' => {
                row.push(std::mem::take(&mut cell));
                closed = false;
            }
            '\n' | '\r' => {
                if c == '\r' {
                    chars.next_if_eq(&'\n');
                }
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
                closed = false;
            }
            '"' if cell.is_empty() && !closed => quoted = true,
            '"' => return Err("unexpected quote in CSV".into()),
            _ if closed => return Err("unexpected character after CSV closing quote".into()),
            _ => cell.push(c),
        }
    }
    if quoted {
        return Err("unterminated quoted CSV field".into());
    }
    if closed || !row.is_empty() || !cell.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    let width = rows.first().ok_or("empty CSV")?.len();
    if rows.iter().any(|r| r.len() != width) {
        return Err("inconsistent CSV row widths".into());
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_records() {
        assert_eq!(
            parse("a,b,c\r\n\"x,y\",\"z\"\"\nw\",\r\n").unwrap()[1],
            ["x,y", "z\"\nw", ""]
        );
        for invalid in ["", "a,b\na", "\"open", "\"x\"z", "a\"b"] {
            assert!(parse(invalid).is_err());
        }
    }
}
