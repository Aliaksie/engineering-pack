# ADR 0003: Presentation rendering delegates formats and keeps the deck contract

Status: Accepted — 2026-12-05

## Context

`craft deck build` turns a deck specification, CSV data and evidence references into an
editable PowerPoint file and a browser preview. Its first version wrote every format itself:
ZIP archives with their CRC32, a CSV parser, the embedded chart workbook and PresentationML,
all inside the shared `platform` crate that every package's hooks run. Craft's value is the
deck contract (stable slide ids, evidence in notes, data change reports, path policy and
diagnostics), not file formats.

Candidates were checked by reading their source and running them, not by their
descriptions:

- `ppt-rs` 0.2.38, the most used Rust PowerPoint writer: every chart embeds the same bundled
  sample workbook, so PowerPoint's Edit Data replaced a chart's values with placeholder cells.
  It pulls 119 runtime crates including `zip` 0.6, and it does not compile without its PDF
  feature.
- `pptxboss-write` and `betteroffice-pptx` write no charts and no speaker notes. Other
  PowerPoint crates were under three months old, rarely used or AGPL.
- python-pptx, PptxGenJS and the Open XML SDK are mature but need Python, Node or .NET at
  run time, which a package that ships only a native executable cannot assume.
- `rust_xlsxwriter` (workbooks), `zip` (archives), `csv` (RFC 4180 parsing) and `layout-rs`
  (layered graph layout) are mature or small, permissively licensed, build with Rust 1.90 and
  run offline. `layout-rs` produced identical positions in 40 separate processes. `dugong`
  needs Rust 1.95; the Graphviz and ELK ports are EPL or GPL.

## Decision

| Responsibility | Choice | Owner |
|---|---|---|
| ZIP archives and CRC32 | INTEGRATE `zip` | dependency |
| Embedded chart workbooks | INTEGRATE `rust_xlsxwriter` | dependency |
| CSV parsing | INTEGRATE `csv` | dependency |
| Graph layout for flow diagrams | INTEGRATE `layout-rs` | dependency |
| PresentationML: slides, text, tables, charts, shapes, connectors, notes, theme | EXTRACT to the `pptx` crate | Craft, replaceable |
| Deck specification, ids, path policy, data digests, dependent slides, publish and recovery, layouts, timeline and sequence geometry, fit warnings, preview | RETAIN in `application` | Craft |
| Hand-written ZIP, CRC32, CSV and workbook code; deck code in `platform` | REMOVE | — |
| Upstream fix for `ppt-rs` chart workbooks | DEFER: useful upstream, but the crate stays unsuitable for its footprint | — |
| `.potx` template import, SVG or raster diagrams, a package-owned executable | DEFER until a request needs them | — |

`pptx` takes a neutral model and returns bytes. It depends on no Craft crate and knows nothing
of decks, evidence, hosts or policy, so a maintained library can replace it behind the same
model without changing `deck.json`, the CLI or the skill. It writes chart caches and the
embedded workbook from the same values, names slides and shapes after their source ids and
produces identical bytes for an identical model. It stays an unpublished workspace crate:
publishing needs proof of use beyond Craft.

Diagrams are native shapes and connectors attached to them, not pictures, so they stay
editable in PowerPoint. Flow diagrams use the `layout-rs` layers; timelines and sequence
diagrams are fixed arithmetic that needs no engine. The diagram source in the deck stays
authoritative. The browser preview draws the same placed elements and says it is not a
rendering of the PowerPoint file.

The presentation code ships in the shared `craft` executable. On aarch64 macOS the release
executable grows from 28.90 MB to 30.24 MB (4.6%); `rust_xlsxwriter` accounts for 0.76 MB of
that. Median startup for a native request stays at 6.1–6.2 ms, and no hook path runs the
deck code. A separate executable for the presentations package would add a release artifact
per target, its own notices and provenance and launcher selection. That cost is not justified
until rendering needs heavy dependencies such as a rasterizer, or the shared executable's size
becomes a constraint.

## Consequences

Craft maintains about 1,100 lines of PresentationML writing and model validation, with tests
for package integrity, chart and workbook agreement, element naming and identical output.
Format behavior is checked against the Open XML SDK and desktop PowerPoint, and a regression
there is Craft's to fix.

`layout-rs` has had no upstream change since 2025-05; it is pinned, small (about 6,000 lines)
and dependency-free. It fails an internal assertion on some graphs with labelled, repeated or
cyclic edges, so Craft ranks nodes from one unlabelled edge per node pair without cycles and
draws every edge itself; that input held across 40,000 generated graphs. If it needs a fix,
vendor it under its MIT license or move to `dugong` once the minimum Rust version allows.
`rust_xlsxwriter` is kept although a one-sheet workbook is small, because its output is tested
against files Excel writes and Edit Data is the part hardest to verify without Excel. Replacing
it with a single-sheet writer over `zip` would save 0.76 MB per executable and change nothing
outside `pptx`.

Long flow edges are straight connectors that can cross other nodes, edge labels are separate
shapes that do not follow a moved connector, and text fit is an estimate. Decks use one blank
layout and the deck theme's colours and fonts; corporate templates are not imported.
