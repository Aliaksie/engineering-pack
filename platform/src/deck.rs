//! Render a presentation and its self-contained browser preview.
mod chart;
mod powerpoint;
mod workbook;
mod zip;

pub struct Slide {
    pub layout: String,
    pub title: String,
    pub body: Vec<String>,
    pub table: Vec<Vec<String>>,
    pub notes: String,
}

fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| {
            matches!(c, '\t' | '\n' | '\r') || (*c >= ' ' && !matches!(c, '\u{fffe}' | '\u{ffff}'))
        })
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn render(title: &str, slides: &[Slide], theme: &str) -> Result<(Vec<u8>, Vec<u8>), String> {
    if theme.len() != 6 || !theme.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid accent color".into());
    }
    let mut html = format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title><style>:root{{--accent:#{theme}}}",
        escape(title)
    );
    html.push_str("body{font:18px/1.5 system-ui;background:#e8ebee;color:#192637;margin:0}main{max-width:68rem;margin:auto}section{background:white;margin:2rem 1rem;padding:clamp(1rem,5vw,4rem);border-top:6px solid var(--accent)}h2{font-size:clamp(1.6rem,4vw,3rem);line-height:1.15}.title{padding-block:10%}.comparison ul{display:grid;grid-template-columns:repeat(auto-fit,minmax(12rem,1fr));gap:2rem}.decision h2{color:var(--accent)}svg{width:100%;height:auto}summary{cursor:pointer}details p{white-space:pre-wrap}td,th{padding:.3rem .6rem;text-align:left}@media print{section{break-after:page;margin:0}details{display:none}}</style><main>");
    for slide in slides {
        html.push_str(&format!(
            "<section class=\"{}\"><h2>{}</h2>",
            escape(&slide.layout),
            escape(&slide.title)
        ));
        if !slide.body.is_empty() {
            html.push_str("<ul>");
            for point in &slide.body {
                html.push_str(&format!("<li>{}</li>", escape(point)));
            }
            html.push_str("</ul>");
        }
        if slide.layout == "chart" {
            chart::validate(&slide.table)?;
            html.push_str(&chart::preview(&slide.table, theme));
        } else if !slide.table.is_empty() {
            let width = slide.table[0].len();
            if width == 0 || slide.table.iter().any(|row| row.len() != width) {
                return Err("table rows must have the same nonzero width".into());
            }
            html.push_str("<table>");
            for row in &slide.table {
                html.push_str("<tr>");
                for cell in row {
                    html.push_str(&format!("<td>{}</td>", escape(cell)));
                }
                html.push_str("</tr>");
            }
            html.push_str("</table>");
        }
        if !slide.notes.is_empty() {
            html.push_str(&format!(
                "<details><summary>Speaker notes</summary><p>{}</p></details>",
                escape(&slide.notes)
            ));
        }
        html.push_str("</section>");
    }
    html.push_str("</main></html>");
    Ok((powerpoint::build(title, slides, theme)?, html.into_bytes()))
}

#[cfg(test)]
mod tests;
