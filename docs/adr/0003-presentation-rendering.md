# ADR 0003: Engineering artifacts keep their source contracts and delegate file formats

Status: Accepted — 2026-12-05; executable amended 2026-12-07

## Context

`craft-artifacts deck build` turns a deck specification, CSV data and evidence references into an
editable PowerPoint file and a browser preview. Its first version wrote every format itself:
ZIP archives with their CRC32, a CSV parser, the embedded chart workbook and PresentationML,
all inside the shared `platform` crate that every package's hooks run. Craft's value is the
deck contract (stable slide ids, evidence in notes, data change reports, path policy and
diagnostics), not file formats.

Decks are the first of several engineering artifacts built from the same project evidence.
Diagrams in particular are wanted outside slides: as editable Draw.io files, as SVG in
documentation and next to Mermaid sources. The optional package is therefore
`craft-artifacts`, and parts that another output can reuse must not depend on PowerPoint.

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
| Diagram specification, validation and layout into a format-neutral scene | RETAIN in `artifacts`, module `diagram` | Craft |
| Stable-id field rules and text width estimates shared by specifications | RETAIN in `artifacts`, modules `spec_fields` and `text_metrics` | Craft |
| Deck specification, path policy, data digests, dependent slides, publish and recovery, slide composition, drawing a diagram scene as slide shapes, fit warnings, preview | RETAIN in `artifacts`, module `deck` | Craft |
| Hand-written ZIP, CRC32, CSV and workbook code; deck code in `platform` | REMOVE | — |
| Upstream fix for `ppt-rs` chart workbooks | DEFER: useful upstream, but the crate stays unsuitable for its footprint | — |
| Draw.io, SVG and Mermaid outputs for diagrams, evidence-backed documents | DEFER to their own changes, each a new consumer of the diagram scene or deck sources | — |
| Format-neutral chart, table and theme models | DEFER until a second output draws charts, tables or themes | — |
| `.potx` template import, raster images | DEFER until a request needs them | — |

`pptx` takes a neutral model and returns bytes. It depends on no Craft crate and knows nothing
of decks, evidence, hosts or policy, so a maintained library can replace it behind the same
model without changing `deck.json`, the CLI or the skill. It writes chart caches and the
embedded workbook from the same values, names slides and shapes after their source ids and
produces identical bytes for an identical model. It stays an unpublished workspace crate:
publishing needs proof of use beyond Craft.

### Boundaries

| Module | Owns | Must not know |
|---|---|---|
| `artifacts::diagram` | The diagram specification (`formatVersion` 1: flow, timeline, sequence), its validation and limits, and its layout into a scene: named nodes, markers, lines and labels in points, with text tones instead of colours | Decks, slides, themes, any file format |
| `artifacts::deck` | The deck specification and its evidence, slide composition, drawing a scene as PowerPoint shapes and attached connectors, theme colours for tones, overflow warnings for PowerPoint's text insets, the browser preview, change reports and publishing | How a diagram is laid out |
| `pptx` | Writing PresentationML from a neutral slide model | Decks, evidence, hosts, policy |

A diagram specification stands alone: it parses and lays out from its own `.json` file
without a deck, and every name in the scene (`node:api`, `edge:api->store`,
`event:launch:label`) becomes the element id in an output. Flow diagrams use the `layout-rs`
layers; timelines and sequence diagrams are fixed arithmetic. A unit test keeps the diagram
module free of output-format references.

In PowerPoint, diagrams are native shapes and connectors attached to them, not pictures, so
they stay editable. The browser preview draws the slide model and says it is not a rendering
of the PowerPoint file.

Charts, tables and themes stay PowerPoint-specific. CSV parsing and its checks have no
PowerPoint types, but a chart or table model shared between outputs would have one consumer
today. The scene's tones let each output pick its own colours, so a diagram output does not
need the deck theme.

### Extension

A new output for diagrams adds an adapter that draws the scene, as the deck adapter does,
and writes its format through a maintained library or a small format crate such as `pptx`.
It keeps the scene's names as ids, produces identical bytes for an identical source and is
checked by a validator for that format. A standalone diagram command reuses the deck's path
policy, which moves to a shared module when that command arrives. Mermaid support converts the
supported subset of the specification; it does not add a second layout.

Not goals: a generic rendering framework or plugin system, carrying edits made in an output
back into the source, raster rendering, network access, and publishing `pptx` as a library.

### Executable

The artifact code first shipped in the shared `craft` executable, which grew by 4.6% on
aarch64 macOS. Every package installs `craft` and every hook starts it, so every user paid for
dependencies only decks use, and more artifact kinds would add more. The `artifacts` crate
now builds its own executable, `craft-artifacts`, and only the `craft-artifacts` package ships
it; `craft` has no deck command and none of these dependencies. That costs a second release
artifact per target with its own size budget, dependency notices and launcher. The package has
no hooks, so the executable needs no session, status line or host setup.
[ADR 0002](0002-module-map-and-boundaries.md#executables) states when a package gets an
executable of its own.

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
