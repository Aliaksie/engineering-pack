//! A browser preview drawn from the same placed elements as the presentation.
//!
//! It shows positions, wrapping estimates, chart data and notes for review before opening
//! PowerPoint. It is not a rendering of the `.pptx`: fonts, autofit and chart styling differ.
use pptx::{ChartKind, Element, End, Frame, Geometry, Paragraph, Presentation, Side};
use std::collections::HashMap;
use std::fmt::Write;

/// One EMU in preview pixels: the slide is 1280 by 720.
const PX: f64 = 1.0 / 9525.0;

fn escape(text: &str) -> String {
    text.chars()
        .filter(|c| matches!(c, '\t' | '\n' | '\r') || *c >= ' ')
        .collect::<String>()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn px(emu: i64) -> f64 {
    (emu as f64 * PX * 10.0).round() / 10.0
}

fn text(svg: &mut String, frame: &Frame, paragraphs: &[Paragraph], middle: bool) {
    let width = frame.width as f64 / 12_700.0 - 14.4;
    let mut lines = Vec::new();
    for p in paragraphs {
        let size = f64::from(p.size) / 100.0;
        let indent = if p.bullet { 27.0 } else { 0.0 };
        for (i, line) in crate::text_metrics::wrap(&p.text, size, width - indent)
            .into_iter()
            .enumerate()
        {
            let bullet = if p.bullet && i == 0 { "• " } else { "" };
            lines.push((format!("{bullet}{line}"), size, p));
        }
    }
    let total: f64 = lines.iter().map(|(_, size, _)| size * 1.2).sum::<f64>() * 4.0 / 3.0;
    let mut y = if middle {
        px(frame.y) + (px(frame.height) - total) / 2.0
    } else {
        px(frame.y) + 7.2 * 4.0 / 3.0
    };
    for (line, size, p) in lines {
        let size_px = size * 4.0 / 3.0;
        y += size_px * 1.2;
        let (x, anchor) = if middle {
            (px(frame.x) + px(frame.width) / 2.0, "middle")
        } else {
            (
                px(frame.x)
                    + 9.6
                    + if p.bullet && !line.starts_with('•') {
                        18.0
                    } else {
                        0.0
                    },
                "start",
            )
        };
        write!(
            svg,
            r##"<text x="{x:.1}" y="{:.1}" font-size="{size_px:.1}" fill="#{}" text-anchor="{anchor}"{}>{}</text>"##,
            y - size_px * 0.25,
            p.color.rgb(),
            if p.bold { r#" font-weight="bold""# } else { "" },
            escape(&line)
        )
        .unwrap();
    }
}

fn point(frame: &Frame, side: Side) -> (f64, f64) {
    let (x, y) = match side {
        Side::Top => (frame.x + frame.width / 2, frame.y),
        Side::Left => (frame.x, frame.y + frame.height / 2),
        Side::Bottom => (frame.x + frame.width / 2, frame.y + frame.height),
        Side::Right => (frame.x + frame.width, frame.y + frame.height / 2),
    };
    (px(x), px(y))
}

fn chart(svg: &mut String, c: &pptx::Chart) {
    let (x, y, w, h) = (
        px(c.frame.x),
        px(c.frame.y),
        px(c.frame.width),
        px(c.frame.height) - 40.0,
    );
    let values = c.series.iter().flat_map(|s| &s.values);
    let high = values.clone().fold(0f64, |a, b| a.max(*b));
    let low = values.fold(0f64, |a, b| a.min(*b));
    let span = (high - low).max(f64::MIN_POSITIVE);
    let bands = c.categories.len() as f64;
    let series = c.series.len() as f64;
    let horizontal = c.kind == ChartKind::Bar;
    let label_room = if horizontal { 160.0 } else { 0.0 };
    let (plot_x, plot_w) = (x + label_room, w - label_room);
    // Value position along the value axis, in pixels from the plot origin.
    let along = |v: f64| {
        if horizontal {
            (v - low) / span * plot_w
        } else {
            (high - v) / span * h
        }
    };
    for (i, category) in c.categories.iter().enumerate() {
        let band = if horizontal {
            h / bands
        } else {
            plot_w / bands
        };
        let start = band * i as f64;
        let label = if horizontal {
            format!(
                r#"<text x="{:.1}" y="{:.1}" font-size="13" text-anchor="end">{}</text>"#,
                plot_x - 8.0,
                y + start + band / 2.0 + 4.0,
                escape(category)
            )
        } else {
            format!(
                r#"<text x="{:.1}" y="{:.1}" font-size="13" text-anchor="middle">{}</text>"#,
                plot_x + start + band / 2.0,
                y + h + 18.0,
                escape(category)
            )
        };
        svg.push_str(&label);
        if c.kind == ChartKind::Line {
            continue;
        }
        for (s, item) in c.series.iter().enumerate() {
            let color = c.colors[s % c.colors.len()].rgb();
            let thickness = band * 0.7 / series;
            let offset = start + band * 0.15 + thickness * s as f64;
            let (a, b) = (along(0f64.clamp(low, high)), along(item.values[i]));
            let (from, size) = (a.min(b), (a - b).abs());
            let rect = if horizontal {
                (plot_x + from, y + offset, size, thickness)
            } else {
                (plot_x + offset, y + from, thickness, size)
            };
            write!(svg, r##"<rect x="{:.1}" y="{:.1}" width="{:.1}" height="{:.1}" fill="#{color}"><title>{}: {}</title></rect>"##, rect.0, rect.1, rect.2, rect.3, escape(&item.name), item.values[i]).unwrap();
        }
    }
    if c.kind == ChartKind::Line {
        let band = plot_w / bands;
        for (s, item) in c.series.iter().enumerate() {
            let color = c.colors[s % c.colors.len()].rgb();
            let points: Vec<String> = item
                .values
                .iter()
                .enumerate()
                .map(|(i, v)| {
                    format!(
                        "{:.1},{:.1}",
                        plot_x + band * (i as f64 + 0.5),
                        y + along(*v)
                    )
                })
                .collect();
            write!(svg, r##"<polyline points="{}" fill="none" stroke="#{color}" stroke-width="3"><title>{}</title></polyline>"##, points.join(" "), escape(&item.name)).unwrap();
        }
    }
    let legend: Vec<String> = c
        .series
        .iter()
        .enumerate()
        .map(|(s, item)| {
            format!(
                r##"<tspan fill="#{}">■</tspan> {}"##,
                c.colors[s % c.colors.len()].rgb(),
                escape(&item.name)
            )
        })
        .collect();
    write!(
        svg,
        r#"<text x="{:.1}" y="{:.1}" font-size="13" text-anchor="middle">{}</text>"#,
        x + w / 2.0,
        y + h + 36.0,
        legend.join("   ")
    )
    .unwrap();
}

fn slide(svg: &mut String, slide: &pptx::Slide, marker: &str) {
    let shapes: HashMap<&str, &Frame> = slide
        .elements
        .iter()
        .filter_map(|e| match e {
            Element::Shape(s) => Some((s.name.as_str(), &s.frame)),
            _ => None,
        })
        .collect();
    // Lines first so labelled shapes sit above them, as connectors are drawn in PowerPoint.
    for element in &slide.elements {
        let Element::Connector(c) = element else {
            continue;
        };
        let end = |e: &End| match e {
            End::Shape { name, side } => point(shapes[name.as_str()], *side),
            End::Point { x, y } => (px(*x), px(*y)),
        };
        let ((x1, y1), (x2, y2)) = (end(&c.from), end(&c.to));
        write!(
            svg,
            r##"<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" stroke="#{}" stroke-width="2"{}{}/>"##,
            c.color.rgb(),
            if c.dashed { r#" stroke-dasharray="6 4""# } else { "" },
            if c.arrow { format!(r#" marker-end="url(#{marker})""#) } else { String::new() }
        )
        .unwrap();
    }
    for element in &slide.elements {
        match element {
            Element::Text(t) => text(svg, &t.frame, &t.paragraphs, false),
            Element::Shape(s) => {
                let f = &s.frame;
                let fill = s
                    .fill
                    .as_ref()
                    .map_or("none".to_owned(), |c| format!("#{}", c.rgb()));
                let stroke = s
                    .line
                    .as_ref()
                    .map_or("none".to_owned(), |c| format!("#{}", c.rgb()));
                let (x, y, w, h) = (px(f.x), px(f.y), px(f.width), px(f.height));
                let style = format!(r#"fill="{fill}" stroke="{stroke}" stroke-width="1.5""#);
                match s.geometry {
                    Geometry::Rectangle => write!(svg, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" {style}/>"#),
                    Geometry::RoundedRectangle => write!(svg, r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{:.1}" {style}/>"#, w.min(h) / 6.0),
                    Geometry::Ellipse => write!(svg, r#"<ellipse cx="{:.1}" cy="{:.1}" rx="{:.1}" ry="{:.1}" {style}/>"#, x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0),
                    Geometry::Diamond => write!(svg, r#"<polygon points="{:.1},{y} {:.1},{:.1} {:.1},{:.1} {x},{:.1}" {style}/>"#, x + w / 2.0, x + w, y + h / 2.0, x + w / 2.0, y + h, y + h / 2.0),
                }
                .unwrap();
                text(svg, f, &s.paragraphs, true);
            }
            Element::Table(t) => {
                let columns = t.rows[0].len() as i64;
                let (cw, rh) = (
                    t.frame.width / columns,
                    t.frame.height / t.rows.len() as i64,
                );
                for (r, row) in t.rows.iter().enumerate() {
                    let (fill, ink) = if r == 0 {
                        (&t.header_fill, &t.header_ink)
                    } else {
                        (&t.body_fill, &t.body_ink)
                    };
                    for (c, cell) in row.iter().enumerate() {
                        let f = Frame {
                            x: t.frame.x + cw * c as i64,
                            y: t.frame.y + rh * r as i64,
                            width: cw,
                            height: rh,
                        };
                        write!(svg, r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#{}" stroke="#FFFFFF"/>"##, px(f.x), px(f.y), px(f.width), px(f.height), fill.rgb()).unwrap();
                        let p = Paragraph {
                            text: cell.clone(),
                            size: t.size,
                            bold: r == 0,
                            color: ink.clone(),
                            font: pptx::Font::Body,
                            bullet: false,
                            align: pptx::Align::Left,
                        };
                        text(svg, &f, &[p], false);
                    }
                }
            }
            Element::Chart(c) => chart(svg, c),
            Element::Connector(_) => {}
        }
    }
}

pub(super) fn html(presentation: &Presentation, warnings: &[String]) -> String {
    let mut html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{}</title><style>body{{font:16px/1.5 system-ui,sans-serif;background:#e8ebee;color:#192637;margin:0}}main{{max-width:72rem;margin:auto;padding:1rem}}figure{{margin:2rem 0}}svg{{width:100%;height:auto;background:#fff;box-shadow:0 1px 4px #0003;font-family:{},sans-serif}}figcaption{{font-size:.9rem;color:#445}}details p{{white-space:pre-wrap;margin:.2rem 0}}.note{{background:#fff8e1;padding:.6rem 1rem}}</style><main><h1>{}</h1><p class="note">Approximate preview generated from the deck source: element positions, estimated text wrapping, chart data and speaker notes. It is not a rendering of the PowerPoint file; open the .pptx to check fonts, fit and charts.</p>"#,
        escape(&presentation.title),
        escape(&presentation.theme.body_font),
        escape(&presentation.title)
    );
    if !warnings.is_empty() {
        html.push_str("<h2>Warnings</h2><ul>");
        for w in warnings {
            write!(html, "<li>{}</li>", escape(w)).unwrap();
        }
        html.push_str("</ul>");
    }
    for (n, s) in presentation.slides.iter().enumerate() {
        write!(
            html,
            r##"<figure id="{}"><svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720" role="img" aria-label="Slide {}"><defs><marker id="arrow-{}" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse"><path d="M0 0L10 5L0 10z" fill="#344454"/></marker></defs>"##,
            escape(&s.name),
            n + 1,
            n + 1
        )
        .unwrap();
        slide(&mut html, s, &format!("arrow-{}", n + 1));
        write!(
            html,
            "</svg><figcaption>Slide {} · id <code>{}</code></figcaption>",
            n + 1,
            escape(&s.name)
        )
        .unwrap();
        if !s.notes.is_empty() {
            html.push_str("<details><summary>Speaker notes</summary>");
            for note in &s.notes {
                write!(html, "<p>{}</p>", escape(note)).unwrap();
            }
            html.push_str("</details>");
        }
        html.push_str("</figure>");
    }
    html.push_str("</main></html>");
    html
}
