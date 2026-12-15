//! Criteria of a Markdown specification: scenarios under `Requirement:` headings (a
//! requirement without scenarios is one criterion), list items that start with a bold ID such
//! as `**FR-001**`, and the items under an `Acceptance Scenarios` or `Acceptance Criteria`
//! label. A change document groups requirements under `ADDED`, `MODIFIED`, `REMOVED` and
//! `RENAMED Requirements` headings. `[NEEDS CLARIFICATION: …]` marks an open question.
use super::{Operation, Parsed, Stated, slug};

#[derive(Clone, Copy, PartialEq)]
enum Section {
    None,
    Added,
    Modified,
    Removed,
    Renamed,
}

struct Requirement {
    name: String,
    line: usize,
    level: usize,
    statement: Vec<String>,
    scenarios: usize,
    section: Section,
}

struct Scenario {
    name: String,
    line: usize,
    steps: Vec<String>,
}

struct Item {
    id: String,
    line: usize,
    lines: Vec<String>,
}

#[derive(Default)]
struct Reader {
    parsed: Parsed,
    section: Option<(Section, usize)>,
    requirement: Option<Requirement>,
    scenario: Option<Scenario>,
    item: Option<Item>,
    /// Inside an acceptance list: the story number it belongs to and how many items it held.
    acceptance: Option<(Option<String>, usize)>,
    /// The `User Story N` heading the reader is under: its number and heading level.
    story: Option<(String, usize)>,
    rename: Option<(String, usize)>,
}

/// `(level, title)` of an ATX heading.
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|c| *c == '#').count();
    let rest = &line[level..];
    ((1..=6).contains(&level) && (rest.is_empty() || rest.starts_with([' ', '\t'])))
        .then(|| (level, rest.trim().trim_end_matches('#').trim()))
}

/// The text after a list marker: `-`, `*`, `+`, `1.` or `1)`.
fn list_item(line: &str) -> Option<&str> {
    let line = line.trim_start();
    if let Some(rest) = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))
    {
        return Some(rest.trim());
    }
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = &line[digits..];
    (digits > 0)
        .then(|| rest.strip_prefix(". ").or_else(|| rest.strip_prefix(") ")))
        .flatten()
        .map(str::trim)
}

/// `name` after a case-insensitive `prefix:`.
fn named<'a>(title: &'a str, prefix: &str) -> Option<&'a str> {
    let head = title.get(..prefix.len())?;
    let rest = title[prefix.len()..].trim_start();
    (head.eq_ignore_ascii_case(prefix) && rest.starts_with(':')).then(|| rest[1..].trim())
}

/// A label naming a list of acceptance criteria, as a heading or a bold line.
fn acceptance_label(text: &str) -> bool {
    let label = text
        .trim()
        .trim_end_matches(':')
        .trim_matches(['*', '_'])
        .trim_end_matches(':')
        .trim()
        .to_ascii_lowercase();
    matches!(
        label.as_str(),
        "acceptance scenarios" | "acceptance criteria" | "acceptance"
    )
}

/// The ID of an item that starts with one in bold: `**FR-001**: …`.
fn bold_id(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("**")?;
    let id = &rest[..rest.find("**")?];
    let (letters, tail) = id.split_once('-')?;
    let valid = (1..=8).contains(&letters.len())
        && letters.chars().all(|c| c.is_ascii_alphabetic())
        && (1..=16).contains(&tail.len())
        && tail.chars().any(|c| c.is_ascii_digit())
        && tail
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    valid.then_some(id)
}

/// The first sentence of `text`, or `fallback`, as the shorter name of a long criterion.
fn heading_of(text: &str, fallback: &str) -> String {
    let first = text
        .split_inclusive(". ")
        .next()
        .unwrap_or(text)
        .trim()
        .to_owned();
    if first.len() < text.len() && crate::values::line_text(&first, super::LENGTH) {
        first
    } else {
        fallback.to_owned()
    }
}

fn joined(lines: &[String]) -> String {
    lines
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

impl Reader {
    fn criterion(
        &mut self,
        id: String,
        group: Option<String>,
        text: String,
        heading: String,
        line: usize,
    ) {
        self.parsed.criteria.push(Stated {
            id,
            group,
            text,
            heading,
            line,
        });
    }

    fn end_item(&mut self) {
        if let Some(item) = self.item.take() {
            let text = joined(&item.lines);
            let heading = heading_of(&text, &item.id);
            self.criterion(item.id, None, text, heading, item.line);
        }
    }

    fn end_scenario(&mut self) {
        let Some(scenario) = self.scenario.take() else {
            return;
        };
        let requirement = self.requirement.as_ref();
        if requirement.is_some_and(|r| matches!(r.section, Section::Removed | Section::Renamed)) {
            return;
        }
        let group = requirement.map(|r| r.name.clone());
        let mut local = slug(&scenario.name);
        if local.is_empty() {
            local = format!("scenario-{}", scenario.line);
        }
        let id = match &group {
            Some(group) if !slug(group).is_empty() => format!("{}/{local}", slug(group)),
            _ => local,
        };
        let heading = format!("Scenario: {}", scenario.name);
        let text = if scenario.steps.is_empty() {
            heading.clone()
        } else {
            format!("{heading} — {}", joined(&scenario.steps))
        };
        self.criterion(id, group, text, heading, scenario.line);
    }

    fn end_requirement(&mut self) {
        self.end_scenario();
        let Some(requirement) = self.requirement.take() else {
            return;
        };
        if requirement.scenarios > 0
            || matches!(requirement.section, Section::Removed | Section::Renamed)
        {
            return;
        }
        let statement = joined(&requirement.statement);
        if statement.is_empty() {
            self.parsed.review.push((
                requirement.line,
                format!(
                    "requirement \"{}\" states neither text nor scenarios",
                    requirement.name
                ),
            ));
            return;
        }
        let mut id = slug(&requirement.name);
        if id.is_empty() {
            id = format!("requirement-{}", requirement.line);
        }
        let heading = format!("Requirement: {}", requirement.name);
        self.criterion(
            id,
            Some(requirement.name),
            statement,
            heading,
            requirement.line,
        );
    }

    fn story_number(&self) -> Option<String> {
        self.story.as_ref().map(|(number, _)| number.clone())
    }

    fn section(&self) -> Section {
        self.section.map_or(Section::None, |(section, _)| section)
    }

    fn heading(&mut self, level: usize, title: &str, number: usize) {
        self.end_item();
        self.end_scenario();
        self.acceptance = None;
        let upper = title.to_ascii_uppercase();
        let section = [
            ("ADDED", Section::Added),
            ("MODIFIED", Section::Modified),
            ("REMOVED", Section::Removed),
            ("RENAMED", Section::Renamed),
        ]
        .into_iter()
        .find(|(word, _)| upper.starts_with(word) && upper.ends_with("REQUIREMENTS"));
        if let Some((_, section)) = section {
            self.end_requirement();
            self.section = Some((section, level));
            self.parsed.delta = true;
            return;
        }
        if self.section.is_some_and(|(_, at)| level <= at) {
            self.end_requirement();
            self.section = None;
        }
        if let Some(name) = named(title, "Requirement") {
            self.end_requirement();
            let section = self.section();
            let operation = match section {
                Section::Added => Some(Operation::Added),
                Section::Modified => Some(Operation::Modified),
                Section::Removed => Some(Operation::Removed),
                Section::Renamed | Section::None => None,
            };
            if let Some(operation) = operation {
                self.parsed
                    .operations
                    .push((name.to_owned(), operation, number));
            }
            self.requirement = Some(Requirement {
                name: name.to_owned(),
                line: number,
                level,
                statement: Vec::new(),
                scenarios: 0,
                section,
            });
            return;
        }
        if let Some(name) = named(title, "Scenario") {
            if let Some(requirement) = self.requirement.as_mut() {
                requirement.scenarios += 1;
            }
            self.scenario = Some(Scenario {
                name: name.to_owned(),
                line: number,
                steps: Vec::new(),
            });
            return;
        }
        if self.requirement.as_ref().is_some_and(|r| level <= r.level) {
            self.end_requirement();
        }
        if self.story.as_ref().is_some_and(|(_, at)| level <= *at) {
            self.story = None;
        }
        let lower = title.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("user story") {
            let number: String = rest
                .trim_start()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            self.story = (!number.is_empty()).then_some((number, level));
        }
        if acceptance_label(title) {
            self.acceptance = Some((self.story_number(), 0));
        }
    }

    /// A `FROM:` or `TO:` line of a renamed requirement.
    fn rename(&mut self, text: &str, number: usize) {
        let text = text.trim_matches(['*', '_']);
        let name = |rest: &str| {
            let rest = rest.trim_start_matches(['*', '_', ':', ' ']);
            let rest = rest.trim_matches('`').trim();
            let rest = rest.trim_start_matches('#').trim();
            named(rest, "Requirement").unwrap_or(rest).to_owned()
        };
        let upper = text.to_ascii_uppercase();
        if upper.starts_with("FROM") {
            self.rename = Some((name(&text[4..]), number));
        } else if upper.starts_with("TO")
            && let Some((from, line)) = self.rename.take()
        {
            self.parsed
                .operations
                .push((from, Operation::Renamed(name(&text[2..])), line));
        }
    }

    fn line(&mut self, raw: &str, number: usize) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some((level, title)) = heading(trimmed).filter(|_| !raw.starts_with([' ', '\t'])) {
            self.heading(level, title, number);
            return;
        }
        let indented = raw.starts_with([' ', '\t']);
        let item = list_item(raw);
        if !indented && acceptance_label(trimmed) && trimmed.starts_with(['*', '_']) {
            self.end_item();
            self.acceptance = Some((self.story_number(), 0));
            return;
        }
        if self.section() == Section::Renamed {
            if let Some(text) = item {
                self.rename(text, number);
            }
            return;
        }
        if let Some(scenario) = self.scenario.as_mut() {
            scenario.steps.push(item.unwrap_or(trimmed).to_owned());
            return;
        }
        if let Some(text) = item.filter(|_| !indented) {
            self.end_item();
            if let Some(id) = bold_id(text) {
                self.item = Some(Item {
                    id: id.to_owned(),
                    line: number,
                    lines: vec![text.to_owned()],
                });
            } else if let Some((story, count)) = self.acceptance.as_mut() {
                *count += 1;
                let id = match story {
                    Some(story) => format!("us{story}-as{count}"),
                    None => format!("as{count}"),
                };
                self.item = Some(Item {
                    id,
                    line: number,
                    lines: vec![text.to_owned()],
                });
            } else if let Some(requirement) = self.requirement.as_mut()
                && requirement.scenarios == 0
            {
                // A requirement's statement may continue as a list.
                requirement.statement.push(text.to_owned());
            }
            return;
        }
        if indented && let Some(open) = self.item.as_mut() {
            open.lines.push(item.unwrap_or(trimmed).to_owned());
            return;
        }
        self.end_item();
        self.acceptance = self.acceptance.take().filter(|_| indented);
        if let Some(requirement) = self.requirement.as_mut()
            && requirement.scenarios == 0
        {
            requirement.statement.push(trimmed.to_owned());
        }
    }
}

/// The text of each `[NEEDS CLARIFICATION: …]` on a line.
pub(super) fn clarifications(line: &str, number: usize, found: &mut Vec<(usize, String)>) {
    const MARKER: &str = "[NEEDS CLARIFICATION";
    let mut rest = line;
    while let Some(start) = rest.find(MARKER) {
        let after = &rest[start + MARKER.len()..];
        let end = after.find(']').unwrap_or(after.len());
        let text = after[..end].trim_start_matches(':').trim();
        found.push((
            number,
            if text.is_empty() {
                "needs clarification".to_owned()
            } else {
                text.to_owned()
            },
        ));
        rest = &after[end..];
    }
}

pub(super) fn parse(text: &str) -> Parsed {
    let mut reader = Reader::default();
    let mut fence: Option<&str> = None;
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let trimmed = raw.trim_start();
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
            continue;
        }
        if let Some(open) = ["```", "~~~"].into_iter().find(|f| trimmed.starts_with(f)) {
            fence = Some(open);
            continue;
        }
        clarifications(raw, number, &mut reader.parsed.clarifications);
        reader.line(raw, number);
    }
    reader.end_item();
    reader.end_requirement();
    let mut parsed = reader.parsed;
    unique(&mut parsed.criteria);
    parsed
}

/// Distinct IDs within one document: a repeated one gets `-2`, `-3`, ….
pub(super) fn unique(criteria: &mut [Stated]) {
    let mut seen: Vec<String> = Vec::new();
    for stated in criteria.iter_mut() {
        let base = stated.id.clone();
        let mut n = 2;
        while seen.contains(&stated.id) {
            stated.id = format!("{base}-{n}");
            n += 1;
        }
        seen.push(stated.id.clone());
    }
}
