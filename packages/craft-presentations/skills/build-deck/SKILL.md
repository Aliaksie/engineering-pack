---
name: build-deck
description: Build or revise PowerPoint decks and sprint demos from project evidence.
---

# Build a presentation

`<package-root>`: `../..` is the package root, relative to this skill's directory (`support\craft.cmd` on Windows).

For a sprint demo, use [prepare a sprint demo](sprint-demo.md). A short request is enough:

> Build a sprint demo for Dev, QA, DevOps and Architecture from PR #42 and its verification handoff. End with the rollout decision.

Use the role, evidence and decision already supplied by Craft or the user. Open the sprint demo guide when this request calls for it.

Identify the audience, the decision they face and the evidence they need. For an existing deck, open its current folder. For a new sprint demo, copy the entire `sprint-demo-example/` directory, including [deck.json](sprint-demo-example/deck.json) and [evidence.md](sprint-demo-example/evidence.md), into the project as `.craft/decks/NAME/` using a fresh deck name. Replace its fictional evidence with the change handoff. For a general presentation, start from the [intake pilot example](example/deck.json) and its [chart data](example/intake.csv).

Edit `deck.json`. Set `version` to 1 and supply `title`, `audience`, `purpose` and an ordered `slides` array. Set a shared accent in `.craft/decks/theme.json` with `{"accent":"235374"}`. An optional hex RGB `theme` in the deck overrides it. Give every slide a stable, unique `id`, a `layout` and a descriptive `title`. Use `title` for the opening, `takeaway` for a finding, `comparison` for alternatives, `chart` for numerical evidence and `decision` for the ask. Write supporting points in `body` as an array of strings. Put presenter context in the `speakerNotes` string and citations in the `sources` string array.

Use `data` on a comparison slide to create an editable PowerPoint table. For a chart, set `data` to a CSV path relative to the deck specification. Include a header, a category column and numeric values. Put units in the heading and verify the slide's conclusion against the rows.

The bundled `support/craft` is a native executable. From the project root, run `<package-root>/support/craft deck build NAME`. Open `.craft/decks/NAME/build/preview.html` and check slide order, text fit, chart labels, units and sources. Open `build/NAME.pptx` inside the deck directory to inspect the presentation and speaker notes. For feedback on one slide, locate its ID, edit the specification or CSV, update dependent claims and rebuild. Keep unrelated slide IDs stable.

When a rebuild reports changed CSV data, report the affected slide IDs and review every conclusion across the deck that depends on the changed values.
