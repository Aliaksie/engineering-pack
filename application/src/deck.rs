//! Build a presentation from a deck specification under `.craft/decks/<name>/`.
//!
//! The specification, its CSV data and diagram sources stay authoritative; the `.pptx`
//! and preview under `build/` are regenerated from them. Slide ids name the slides in the
//! presentation, and recorded data digests report which slides changed between builds.
mod compose;
mod data;
mod diagram;
mod fit;
mod output;
mod preview;

use crate::spec_fields::{identifier, text};
use craft_platform::files::read_bounded;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Component, Path},
};

const MAX_INPUT: usize = 8 * 1024 * 1024;
/// Rows below a table's header that fit on a slide at a readable size.
const MAX_TABLE_ROWS: usize = 12;
const DECK_FIELDS: &[&str] = &["version", "title", "audience", "purpose", "theme", "slides"];
const SLIDE_FIELDS: &[&str] = &[
    "id",
    "layout",
    "title",
    "body",
    "data",
    "chart",
    "diagram",
    "speakerNotes",
    "sources",
    "dependsOn",
];

/// A warning for each field the specification does not define; a misspelled field would
/// otherwise drop its content without notice.
fn unknown_fields(value: &Value, known: &[&str], owner: &str) -> Vec<String> {
    value
        .as_object()
        .into_iter()
        .flat_map(|fields| fields.keys())
        .filter(|key| !known.contains(&key.as_str()))
        .map(|key| format!("{owner}: unknown field {key} is ignored"))
        .collect()
}

/// A deck name becomes `NAME.pptx`; Windows reserves device names and drops a trailing dot.
fn valid_deck_name(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !reserved
}

/// Theme fonts reach the presentation and the preview's style sheet; a font name holds
/// letters, digits, spaces, `-`, `_` and `.`.
fn font_name(value: &str) -> Result<String, String> {
    if value.chars().count() > 64
        || !value
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
    {
        return Err(format!(
            "font {value:?} must be at most 64 letters, digits, spaces, '-', '_' or '.'"
        ));
    }
    Ok(value.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layout {
    Title,
    Takeaway,
    Comparison,
    Chart,
    Decision,
    Diagram,
}

struct SlideSpec {
    id: String,
    layout: Layout,
    title: String,
    body: Vec<String>,
    notes: Vec<String>,
    sources: Vec<String>,
    table: Vec<Vec<String>>,
    chart: pptx::ChartKind,
    diagram: Option<crate::diagram::Diagram>,
    depends_on: Vec<String>,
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

/// Read a regular file below `folder` by a relative path without symlinks or parent steps.
pub(super) fn input(folder: &Path, relative: &str) -> Result<String, String> {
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
    let bytes = read_bounded(&path, MAX_INPUT).map_err(|e| format!("{relative}: {e}"))?;
    String::from_utf8(bytes).map_err(|e| format!("{relative}: {e}"))
}

fn with_extension<'a>(value: &'a Value, key: &str, extension: &str) -> Result<&'a str, String> {
    let path = text(value, key)?;
    if !Path::new(path)
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(extension))
    {
        return Err(format!("{key} must name a .{extension} file"));
    }
    Ok(path)
}

/// Parse one slide. Returns the digest of the files it reads, if any.
fn slide(folder: &Path, value: &Value) -> Result<(SlideSpec, Option<String>), String> {
    let layout = match text(value, "layout")? {
        "title" => Layout::Title,
        "takeaway" => Layout::Takeaway,
        "comparison" => Layout::Comparison,
        "chart" => Layout::Chart,
        "decision" => Layout::Decision,
        "diagram" => Layout::Diagram,
        other => return Err(format!("unknown layout {other}")),
    };
    let mut read = Vec::new();
    let table = if value.get("data").is_some() {
        let path = with_extension(value, "data", "csv")?;
        let contents = input(folder, path)?;
        let table = data::parse(&contents)?;
        read.push(contents);
        table
    } else {
        Vec::new()
    };
    if layout == Layout::Chart {
        data::chart(&table)?;
    } else if table.len() > MAX_TABLE_ROWS + 1 {
        return Err(format!(
            "a table holds at most {MAX_TABLE_ROWS} rows below its header; split the data across slides"
        ));
    }
    let chart = match value.get("chart").map(Value::as_str) {
        None | Some(Some("bar")) => pptx::ChartKind::Bar,
        Some(Some("column")) => pptx::ChartKind::Column,
        Some(Some("line")) => pptx::ChartKind::Line,
        Some(_) => return Err("chart must be bar, column or line".into()),
    };
    let diagram = match value.get("diagram") {
        None => None,
        Some(Value::String(_)) => {
            let path = with_extension(value, "diagram", "json")?;
            let contents = input(folder, path)?;
            let source: Value =
                serde_json::from_str(&contents).map_err(|e| format!("{path}: {e}"))?;
            read.push(contents);
            Some(crate::diagram::parse(&source).map_err(|e| format!("{path}: {e}"))?)
        }
        Some(source) => Some(crate::diagram::parse(source)?),
    };
    if (layout == Layout::Diagram) != diagram.is_some() {
        return Err("a diagram slide needs a diagram, and only a diagram slide takes one".into());
    }
    if layout == Layout::Diagram && !table.is_empty() {
        return Err("a diagram slide takes no data".into());
    }
    let mut notes: Vec<String> = match value.get("speakerNotes") {
        None => Vec::new(),
        Some(v) => vec![
            v.as_str()
                .ok_or("speakerNotes must be a string")?
                .to_owned(),
        ],
    };
    let sources = strings(value, "sources")?;
    if !sources.is_empty() {
        notes.push("Sources:".into());
        notes.extend(sources.iter().cloned());
    }
    let digest = (!read.is_empty()).then(|| craft_engine::hash(read.join("\0").as_bytes()));
    Ok((
        SlideSpec {
            id: String::new(),
            layout,
            title: text(value, "title")?.into(),
            body: strings(value, "body")?,
            notes,
            sources,
            table,
            chart,
            diagram,
            depends_on: strings(value, "dependsOn")?,
        },
        digest,
    ))
}

const DEFAULT_ACCENTS: [&str; 6] = ["28547A", "B74E20", "20806A", "855BA2", "BD8616", "577FA0"];

fn color(value: &str) -> pptx::Color {
    pptx::Color::new(value).expect("built-in colour")
}

/// The shared `.craft/decks/theme.json`, then the deck's `theme`: an accent colour string or
/// an object with `accent`, `palette` and `fonts`.
fn theme(spec: &Value, decks: &Path) -> Result<pptx::Theme, String> {
    let shared = match fs::symlink_metadata(decks.join("theme.json")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("theme.json: {error}")),
        Ok(_) => {
            let value: Value = serde_json::from_str(&input(decks, "theme.json")?)
                .map_err(|error| format!("theme.json: {error}"))?;
            if !value.is_object() {
                return Err("theme.json must be an object".into());
            }
            Some(value)
        }
    };
    let own = match spec.get("theme") {
        None => None,
        Some(Value::String(accent)) => Some(json!({ "accent": accent })),
        Some(value @ Value::Object(_)) => Some(value.clone()),
        Some(_) => return Err("theme must be a hex RGB string or an object".into()),
    };
    // The shared theme names the accent unless the deck sets its own.
    if let Some(shared) = &shared
        && own.as_ref().is_none_or(|own| own.get("accent").is_none())
    {
        text(shared, "accent").map_err(|error| format!("theme.json: {error}"))?;
    }
    let mut accents = DEFAULT_ACCENTS.map(color);
    let mut fonts = ["Arial".to_owned(), "Arial".to_owned()];
    for layer in [shared, own].into_iter().flatten() {
        if let Some(accent) = layer.get("accent") {
            let accent = accent
                .as_str()
                .ok_or("theme accent must be a hex RGB string")?;
            accents[0] = pptx::Color::new(accent).map_err(|e| format!("theme accent: {e}"))?;
        }
        let palette = strings(&layer, "palette").map_err(|e| format!("theme {e}"))?;
        if palette.len() > 5 {
            return Err("theme palette takes at most five colours after the accent".into());
        }
        for (slot, value) in accents[1..].iter_mut().zip(&palette) {
            *slot = pptx::Color::new(value).map_err(|e| format!("theme palette: {e}"))?;
        }
        if let Some(chosen) = layer.get("fonts") {
            for (slot, key) in fonts.iter_mut().zip(["heading", "body"]) {
                if chosen.get(key).is_some() {
                    *slot = text(chosen, key)
                        .and_then(font_name)
                        .map_err(|e| format!("theme fonts: {e}"))?;
                }
            }
        }
    }
    let [heading_font, body_font] = fonts;
    Ok(pptx::Theme {
        dark: color("142536"),
        light: color("FFFFFF"),
        dark2: color("344454"),
        light2: color("EEF2F4"),
        accents,
        heading_font,
        body_font,
    })
}

/// What a build produced and what the author should review.
pub struct Report {
    pub message: String,
    pub changed: Vec<String>,
    pub review: Vec<String>,
    pub warnings: Vec<String>,
}

pub fn build(root: &Path, name: &str) -> Result<Report, String> {
    if !valid_deck_name(name) {
        return Err(format!(
            "invalid deck name {name:?}: use letters, digits, '-', '_' or '.', not starting or ending with '.' and not a Windows device name such as CON or NUL"
        ));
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
    let mut notices = unknown_fields(&spec, DECK_FIELDS, "deck.json");
    let title = text(&spec, "title")?;
    text(&spec, "audience")?;
    text(&spec, "purpose")?;
    let theme = theme(&spec, &root.join(".craft/decks"))?;
    let values = spec["slides"]
        .as_array()
        .filter(|s| !s.is_empty())
        .ok_or("slides must be a nonempty array")?;
    let mut ids = HashSet::new();
    let mut slides = Vec::new();
    let mut digests = BTreeMap::new();
    for value in values {
        let id = identifier(value, "id")?;
        if !ids.insert(id.clone()) {
            return Err(format!("duplicate slide id {id}"));
        }
        let (mut slide, digest) = slide(&folder, value).map_err(|e| format!("slide {id}: {e}"))?;
        let owner = format!("slide {id}");
        notices.extend(unknown_fields(value, SLIDE_FIELDS, &owner));
        if value.get("chart").is_some() && slide.layout != Layout::Chart {
            notices.push(format!(
                "{owner}: chart applies only to a chart slide and is ignored"
            ));
        }
        slide.id = id.clone();
        digests.insert(id, digest);
        slides.push(slide);
    }
    for slide in &slides {
        if let Some(target) = slide
            .depends_on
            .iter()
            .find(|t| **t == slide.id || !ids.contains(*t))
        {
            return Err(format!(
                "slide {}: dependsOn names unknown slide {target}",
                slide.id
            ));
        }
    }
    let (presentation, mut warnings) = compose::presentation(title, theme, &slides)?;
    let pptx = pptx::write(&presentation)?;
    warnings.extend(notices);
    warnings.sort();
    let html = preview::html(&presentation, &warnings);
    let published = output::publish(&folder, name, &pptx, html.as_bytes(), &digests)
        .map_err(|e| format!("deck output: {e}"))?;
    let changed = published.changed;
    warnings.extend(published.notes);
    let review: Vec<String> = slides
        .iter()
        .filter(|s| !changed.contains(&s.id) && s.depends_on.iter().any(|d| changed.contains(d)))
        .map(|s| s.id.clone())
        .collect();
    let mut message = format!("Built .craft/decks/{name}/build/{name}.pptx and build/preview.html");
    if !changed.is_empty() {
        message.push_str(&format!("\nData changed on slides {}.", changed.join(", ")));
        if !review.is_empty() {
            message.push_str(&format!(
                " Slides that declare a dependency on them: {}.",
                review.join(", ")
            ));
        }
        message.push_str(" Review every conclusion that depends on the changed values.");
    }
    for warning in &warnings {
        message.push_str(&format!("\nWarning: {warning}"));
    }
    Ok(Report {
        message,
        changed,
        review,
        warnings,
    })
}

#[cfg(test)]
mod tests;
