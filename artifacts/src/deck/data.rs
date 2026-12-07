/// Parse CSV text into rows of equal width. Quoting follows RFC 4180 as the `csv` crate
/// reads it, which is also how spreadsheet applications open the file.
pub(super) fn parse(text: &str) -> Result<Vec<Vec<String>>, String> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(false)
        .from_reader(text.trim_start_matches('\u{feff}').as_bytes());
    let rows = reader
        .records()
        .map(|record| {
            record
                .map(|r| r.iter().map(str::to_owned).collect::<Vec<_>>())
                .map_err(|e| format!("CSV: {e}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if rows.is_empty() {
        return Err("empty CSV".into());
    }
    Ok(rows)
}

/// A header naming the category column and each series, then categories with finite values.
pub(super) fn chart(table: &[Vec<String>]) -> Result<(), String> {
    let valid = table.len() >= 2
        && table[0].len() >= 2
        && table[0].iter().all(|s| !s.trim().is_empty())
        && table[1..]
            .iter()
            .all(|r| !r[0].trim().is_empty() && r[1..].iter().all(|s| number(s).is_some()));
    if valid {
        Ok(())
    } else {
        Err("chart requires a CSV header, categories and finite numeric values".into())
    }
}

pub(super) fn number(cell: &str) -> Option<f64> {
    cell.trim().parse::<f64>().ok().filter(|n| n.is_finite())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_records_and_rejected_shapes() {
        assert_eq!(
            parse("\u{feff}a,b,c\r\n\"x,y\",\"z\"\"\nw\",\r\n").unwrap()[1],
            ["x,y", "z\"\nw", ""]
        );
        for invalid in ["", "a,b\na", "a,b\n\"x\nc,d,e"] {
            assert!(parse(invalid).is_err(), "{invalid:?}");
        }
        let chart_table = parse("Team,Hours\nOps,1.5\nQA,-2").unwrap();
        assert!(chart(&chart_table).is_ok());
        for invalid in [
            "Team,Hours\nOps,NaN",
            "Team,Hours\n,1",
            "Team\nOps",
            "Team,Hours",
        ] {
            assert!(chart(&parse(invalid).unwrap()).is_err(), "{invalid:?}");
        }
    }
}
