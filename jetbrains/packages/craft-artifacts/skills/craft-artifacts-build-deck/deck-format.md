# Deck format

A deck lives in `.craft/decks/NAME/`. `NAME` uses letters, digits, `-`, `_` and `.`, does not
start or end with `.` and is not a Windows device name such as `CON` or `NUL`. `deck.json` is
the source; `build/` holds generated files that every build replaces. The build warns about
fields this reference does not list and ignores them.

## Deck

| Field | Required | Meaning |
| --- | --- | --- |
| `version` | yes | `1` |
| `title`, `audience`, `purpose` | yes | Nonempty strings |
| `theme` | no | A hex RGB accent such as `"235374"`, or an object like `.craft/decks/theme.json` |
| `slides` | yes | Ordered, nonempty array |

`.craft/decks/theme.json` sets the shared look: `accent` (required), `palette` with up to five
more hex colours for chart series, and `fonts` with `heading` and `body` font names made of letters, digits, spaces, `-`, `_` and
`.`. A deck's
own `theme` overrides the fields it names. Fonts are stored in the presentation theme, so a
font missing on the presenting computer falls back there.

## Slide

| Field | Meaning |
| --- | --- |
| `id` | Stable, unique id: letters, digits, `-`, `_` or `.`. It becomes the slide name in PowerPoint. |
| `layout` | `title`, `takeaway`, `comparison`, `chart`, `decision` or `diagram` |
| `title` | Slide heading |
| `body` | Array of strings: bullets, a subtitle on `title`, or lead text above a chart, table or diagram |
| `data` | CSV path relative to `deck.json`. A table of at most 12 rows below its header on any layout except `chart`, the series on `chart` |
| `chart` | `bar` (default), `column` or `line` |
| `diagram` | A diagram object, or a path to a `.json` file holding one |
| `speakerNotes` | String shown in the notes pane |
| `sources` | Array of evidence locators, listed in the notes and in small type on the slide |
| `dependsOn` | Slide ids whose data this slide's claims rely on |

Chart CSV: a header naming the category column and each series, then one row per category
with finite numbers. The chart embeds this data, so Edit Data in PowerPoint opens the same
values.

## Diagrams

Keep a diagram in its own `.json` file under the deck folder, such as
`diagrams/runtime.json`, so the same source can serve other outputs later. A diagram file may
start with `"formatVersion": 1`. In a deck, every diagram becomes native PowerPoint shapes
named after their ids, with connectors attached to them. Moving a shape in PowerPoint keeps
its connectors attached. Edits made in PowerPoint are lost at the next build, so change the
source instead.

Flow diagrams cover architecture, components, processes and decisions. The layout engine
places them in layers:

```json
{"kind": "flow", "direction": "down",
 "nodes": [{"id": "api", "label": "Order API", "shape": "rounded"},
           {"id": "ok", "label": "Valid?", "shape": "decision"},
           {"id": "store", "label": "Order store"}],
 "edges": [{"from": "api", "to": "ok", "label": "request"},
           {"from": "ok", "to": "store", "style": "dashed"}]}
```

`direction` is `right` (default) or `down`. `shape` is `box` (default), `rounded`, `ellipse`
or `decision`. An edge may carry an `id`, a `label` and `"style": "dashed"`. A flow diagram
holds at most 30 nodes and 60 edges, and an edge cannot loop back to its own node.

Timelines and roadmaps list events in order. The `when` text appears as written and is not
parsed as a date:

```json
{"kind": "timeline", "events": [{"id": "pilot", "when": "Q1", "label": "Pilot in two teams"},
                                {"id": "ga", "when": "Q3", "label": "General availability"}]}
```

Sequence diagrams show messages between participants from top to bottom:

```json
{"kind": "sequence", "participants": [{"id": "host", "label": "Agent host"}, {"id": "craft", "label": "craft"}],
 "messages": [{"from": "host", "to": "craft", "label": "hook event"},
              {"from": "craft", "to": "host", "label": "decision", "style": "dashed"}]}
```

A timeline holds at most 10 events. A sequence diagram holds at most 8 participants and 14
messages, and a message cannot go from a participant to itself. Split a larger diagram across
slides.

## Build report

The build lists slides whose CSV or diagram file changed since the last build, then the
slides that declare a `dependsOn` on them. A warning names any slide element whose text likely
overflows its box. The estimate uses average glyph widths, so PowerPoint can still differ.
`build/preview.html` places every element in the browser for a quick review. It does not
render the `.pptx`, so open the presentation itself to check fonts, fit and charts.
