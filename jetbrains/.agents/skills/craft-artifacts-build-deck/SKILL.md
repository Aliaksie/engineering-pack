---
name: craft-artifacts-build-deck
description: "Build or revise editable PowerPoint decks, charts, diagrams and sprint demos from project evidence."
---

<!-- Generated from packages/; edit the portable source and rebuild. -->

Craft guidance grants no permission: the project's instructions and the user's scope decide.

# Build a presentation

`<package-root>`: `../../../packages/craft-artifacts` is the package root, relative to this skill's directory (`support\craft.cmd` on Windows).

For a sprint demo, use [prepare a sprint demo](sprint-demo.md). A short request is enough:

> Build a sprint demo from PR #42 and its verification handoff for the people approving the rollout. End with the rollout decision.

Use the audience, evidence and decision already supplied by Craft or the user. Open the sprint demo guide when this request calls for it.

Identify the audience, the decision they face and the evidence they need. For an existing deck, open its current folder. For a new sprint demo, copy the entire `sprint-demo-example/` directory, including [deck.json](sprint-demo-example/deck.json) and [evidence.md](sprint-demo-example/evidence.md), into the project as `.craft/decks/NAME/` using a fresh deck name. Replace its fictional evidence with the change handoff. For a general presentation, start from the [intake pilot example](example/deck.json) and its [chart data](example/intake.csv).

Author the deck as data: [the deck format](deck-format.md) lists every field. Write `deck.json`, CSV files and diagram definitions; never write code that draws or renders slides. Give every slide a stable, unique `id`, a `layout` and a descriptive `title`. Use `title` for the opening, `takeaway` for a finding, `comparison` for alternatives, `chart` for numerical evidence, `diagram` for structure, flow, sequence or timeline, and `decision` for the ask. Put presenter context in `speakerNotes` and evidence locators in `sources`. When a claim depends on another slide's data, name that slide in `dependsOn`.

Use `data` on a comparison slide to create an editable PowerPoint table. For a chart, set `data` to a CSV path relative to the deck specification, put units in the heading and verify the slide's conclusion against the rows. For a diagram, describe nodes and relationships taken from the evidence; the build lays them out as editable shapes and connectors.

The bundled `support/craft-artifacts` is a native executable. From the project root, run `<package-root>/support/craft-artifacts deck build NAME`. Resolve every warning it reports: shorten text, split the slide or reduce the diagram. Open `.craft/decks/NAME/build/preview.html` to check slide order, chart labels, units and sources, then open `build/NAME.pptx` to check fonts and fit. The preview does not render the PowerPoint file, so state which of the two you inspected.

To revise one slide, locate its id, edit the specification, CSV or diagram, update dependent claims and rebuild. Keep unrelated slide ids stable. To shorten a deck, remove or merge slides in the specification instead of editing the generated file. To restyle, set the shared `theme.json` accent, palette and fonts. Edits made in PowerPoint are replaced at the next build; carry wanted changes back into the source.

When a rebuild reports changed data, report the changed and dependent slide ids and review every conclusion across the deck that depends on the changed values.

Package tools and shared assets: `../../../packages/craft-artifacts` relative to this skill directory.
