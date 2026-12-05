mod csv;
mod output;

use craft_platform::deck::{Slide, render};
use craft_platform::files::read_bounded;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Component, Path},
};

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| format!("{key} must be a nonempty string"))
}

fn strings(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let Some(v) = value.get(key) else {
        return Ok(Vec::new());
    };
    v.as_array()
        .ok_or_else(|| format!("{key} must be a string array"))?
        .iter()
        .map(|s| {
            s.as_str()
                .map(str::to_owned)
                .ok_or_else(|| format!("{key} must contain strings"))
        })
        .collect()
}

fn input(folder: &Path, relative: &str) -> Result<String, String> {
    if relative.contains(['\\', ':']) {
        return Err(format!("invalid input path {relative}"));
    }
    let mut path = folder.to_owned();
    for component in Path::new(relative).components() {
        match component {
            Component::Normal(part) => path.push(part),
            Component::CurDir => continue,
            _ => return Err(format!("invalid input path {relative}")),
        }
        if fs::symlink_metadata(&path)
            .map_err(|e| format!("{relative}: {e}"))?
            .is_symlink()
        {
            return Err(format!("symlink in input path {relative}"));
        }
    }
    let bytes = read_bounded(&path, 8 * 1024 * 1024).map_err(|e| format!("{relative}: {e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("{relative}: {e}"))
}

fn slide(folder: &Path, value: &Value) -> Result<(Slide, Option<String>), String> {
    let layout = text(value, "layout")?;
    if !matches!(
        layout,
        "title" | "takeaway" | "comparison" | "chart" | "decision"
    ) {
        return Err(format!("unknown layout {layout}"));
    }
    let (table, digest) = if value.get("data").is_some() {
        let path = text(value, "data")?;
        if !Path::new(path)
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("csv"))
        {
            return Err("data must name a CSV file".into());
        }
        let contents = input(folder, path)?;
        (
            csv::parse(&contents)?,
            Some(craft_engine::hash(contents.as_bytes())),
        )
    } else {
        (Vec::new(), None)
    };
    if layout == "chart"
        && (table.len() < 2
            || table[0].len() < 2
            || table[0].iter().any(|s| s.trim().is_empty())
            || table[1..].iter().any(|r| {
                r[0].trim().is_empty()
                    || r[1..]
                        .iter()
                        .any(|s| !s.trim().parse::<f64>().is_ok_and(f64::is_finite))
            }))
    {
        return Err("chart requires a CSV header, categories and finite numeric values".into());
    }
    let mut notes = value
        .get("speakerNotes")
        .map(|v| v.as_str().ok_or("speakerNotes must be a string"))
        .transpose()?
        .unwrap_or("")
        .to_owned();
    let sources = strings(value, "sources")?;
    if !sources.is_empty() {
        notes.push_str(&format!("\nSources:\n{}", sources.join("\n")));
    }
    Ok((
        Slide {
            layout: layout.into(),
            title: text(value, "title")?.into(),
            body: strings(value, "body")?,
            table,
            notes,
        },
        digest,
    ))
}

fn theme_color(spec: &Value, decks: &Path) -> Result<String, String> {
    let color = match spec.get("theme") {
        Some(value) => value
            .as_str()
            .ok_or("theme must be a hex RGB string")?
            .to_owned(),
        None => match fs::symlink_metadata(decks.join("theme.json")) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => "28547A".to_owned(),
            Err(error) => return Err(format!("theme.json: {error}")),
            Ok(_) => {
                let shared: Value = serde_json::from_str(&input(decks, "theme.json")?)
                    .map_err(|error| format!("theme.json: {error}"))?;
                text(&shared, "accent")
                    .map_err(|error| format!("theme.json: {error}"))?
                    .to_owned()
            }
        },
    };
    let rgb = color.strip_prefix('#').unwrap_or(&color);
    if rgb.len() != 6 || !rgb.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("theme must be a six-digit hex RGB color".into());
    }
    Ok(rgb.to_owned())
}

pub fn build(root: &Path, name: &str) -> Result<String, String> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        || matches!(name, "." | "..")
    {
        return Err("invalid deck name".into());
    }
    let mut folder = root.to_path_buf();
    for part in [".craft", "decks", name] {
        folder.push(part);
        if !fs::symlink_metadata(&folder)
            .map_err(|e| format!("{}: {e}", folder.display()))?
            .is_dir()
        {
            return Err(format!(
                "expected a workspace directory at {}",
                folder.display()
            ));
        }
    }
    let spec: Value = serde_json::from_str(&input(&folder, "deck.json")?)
        .map_err(|e| format!("deck.json: {e}"))?;
    if spec["version"].as_u64() != Some(1) {
        return Err("expected deck version 1".into());
    }
    let title = text(&spec, "title")?;
    text(&spec, "audience")?;
    text(&spec, "purpose")?;
    let theme = theme_color(&spec, &root.join(".craft/decks"))?;
    let values = spec["slides"]
        .as_array()
        .filter(|s| !s.is_empty())
        .ok_or("slides must be a nonempty array")?;
    let mut ids = HashSet::new();
    let mut slides = Vec::new();
    let mut digests = BTreeMap::new();
    for value in values {
        let id = text(value, "id")?;
        if !ids.insert(id) {
            return Err(format!("duplicate slide id {id}"));
        }
        let (slide, digest) = slide(&folder, value).map_err(|e| format!("slide {id}: {e}"))?;
        digests.insert(id.to_owned(), digest);
        slides.push(slide);
    }
    let (pptx, preview) = render(title, &slides, &theme)?;
    let changed = output::publish(&folder, name, &pptx, &preview, &digests)
        .map_err(|e| format!("deck output: {e}"))?;
    let mut message = format!("Built .craft/decks/{name}/build/{name}.pptx and build/preview.html");
    if !changed.is_empty() {
        message.push_str(&format!(
            "\nCSV data changed on slides {}. Review conclusions across the deck that depend on the changed values.",
            changed.join(", ")
        ));
    }
    Ok(message)
}

#[cfg(test)]
mod tests;
