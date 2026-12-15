//! Criteria of a Gherkin feature file: one per `Scenario`, `Example`, `Scenario Outline` or
//! `Scenario Template`, with its steps; a `Rule` groups the scenarios under it. Background
//! steps, tables and doc strings are context, not criteria. Only English keywords are read.
use super::{Parsed, Stated, markdown, slug};

const SCENARIOS: &[&str] = &[
    "Scenario Outline",
    "Scenario Template",
    "Scenario",
    "Example",
];
const STEPS: &[&str] = &["Given ", "When ", "Then ", "And ", "But ", "* "];

struct Scenario {
    keyword: &'static str,
    name: String,
    line: usize,
    group: Option<String>,
    steps: Vec<String>,
}

fn keyword<'a>(line: &'a str, word: &str) -> Option<&'a str> {
    line.strip_prefix(word)?.strip_prefix(':').map(str::trim)
}

fn end(scenario: Option<Scenario>, parsed: &mut Parsed) {
    let Some(scenario) = scenario else {
        return;
    };
    let mut local = slug(&scenario.name);
    if local.is_empty() {
        local = format!("scenario-{}", scenario.line);
    }
    let id = match scenario.group.as_deref().map(slug) {
        Some(group) if !group.is_empty() => format!("{group}/{local}"),
        _ => local,
    };
    let heading = format!("{}: {}", scenario.keyword, scenario.name);
    let text = if scenario.steps.is_empty() {
        heading.clone()
    } else {
        format!("{heading} — {}", scenario.steps.join(" "))
    };
    parsed.criteria.push(Stated {
        id,
        group: scenario.group,
        text,
        heading,
        line: scenario.line,
    });
}

pub(super) fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let mut scenario: Option<Scenario> = None;
    let mut rule: Option<String> = None;
    let mut collecting = false;
    let mut docstring: Option<&str> = None;
    for (index, raw) in text.lines().enumerate() {
        let number = index + 1;
        let line = raw.trim();
        markdown::clarifications(raw, number, &mut parsed.clarifications);
        if let Some(delimiter) = docstring {
            if line.starts_with(delimiter) {
                docstring = None;
            }
            continue;
        }
        if let Some(delimiter) = ["\"\"\"", "```"].into_iter().find(|d| line.starts_with(d)) {
            docstring = Some(delimiter);
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            if let Some(language) = comment
                .trim()
                .strip_prefix("language:")
                .map(str::trim)
                .filter(|language| !language.eq_ignore_ascii_case("en"))
            {
                return Parsed {
                    review: vec![(
                        number,
                        format!(
                            "uses Gherkin keywords of language {language}; only English keywords are read"
                        ),
                    )],
                    clarifications: parsed.clarifications,
                    ..Parsed::default()
                };
            }
            continue;
        }
        if line.is_empty() || line.starts_with('@') || line.starts_with('|') {
            continue;
        }
        if keyword(line, "Feature").is_some() {
            continue;
        }
        if let Some(name) = keyword(line, "Rule") {
            end(scenario.take(), &mut parsed);
            rule = Some(name.to_owned());
            collecting = false;
            continue;
        }
        if keyword(line, "Background").is_some() {
            end(scenario.take(), &mut parsed);
            collecting = false;
            continue;
        }
        if keyword(line, "Examples").is_some() || keyword(line, "Scenarios").is_some() {
            collecting = false;
            continue;
        }
        if let Some((word, name)) = SCENARIOS
            .iter()
            .find_map(|word| keyword(line, word).map(|name| (*word, name)))
        {
            end(scenario.take(), &mut parsed);
            scenario = Some(Scenario {
                keyword: word,
                name: name.to_owned(),
                line: number,
                group: rule.clone(),
                steps: Vec::new(),
            });
            collecting = true;
            continue;
        }
        if collecting
            && STEPS.iter().any(|step| line.starts_with(step))
            && let Some(open) = scenario.as_mut()
        {
            open.steps.push(line.to_owned());
        }
    }
    end(scenario, &mut parsed);
    markdown::unique(&mut parsed.criteria);
    parsed
}
