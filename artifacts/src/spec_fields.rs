//! Field rules shared by project-owned artifact specifications, such as decks and diagrams.
use serde_json::Value;

/// A required, nonempty string field.
pub(crate) fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| format!("{key} must be a nonempty string"))
}

/// A stable id: 1–64 ASCII letters, digits, `-`, `_` or `.`, kept in every generated output.
pub(crate) fn identifier(value: &Value, key: &str) -> Result<String, String> {
    let id = text(value, key)?;
    if id.len() > 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!(
            "{key} {id:?} must be 1–64 letters, digits, '-', '_' or '.'"
        ));
    }
    Ok(id.to_owned())
}
