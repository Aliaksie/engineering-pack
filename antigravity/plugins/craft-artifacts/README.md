# Craft Artifacts

Install this optional package to build editable engineering artifacts from specifications, data and diagrams kept in the project. It currently builds PowerPoint decks through the `craft-artifacts-build-deck` skill. It includes a [working example](skills/craft-artifacts-build-deck/example/deck.json) for an operations director deciding whether to extend an intake pilot.

In a Craft source checkout, build the included architecture review:

```sh
npm run deck -- build runtime-ownership
```

Open `.craft/decks/runtime-ownership/build/runtime-ownership.pptx` in PowerPoint. Its chart opens its data in Edit Data, its table cells are editable, and its architecture diagram is made of shapes and attached connectors. The adjacent `preview.html` places the same elements in a browser for a quick review; it is not a rendering of the PowerPoint file. Edit the JSON, CSV and diagram files to keep revisions across builds. Rebuilding replaces manual edits to the generated files. If a build was interrupted, the next build restores the previous output and keeps a generated file you edited since as `NAME.edited-…` beside it.

In a consumer project, author `.craft/decks/NAME/deck.json` and run `<package-root>/support/craft-artifacts deck build NAME` from the project root. The package bundles its own `craft-artifacts` executable for Linux x64 and arm64, macOS arm64 and Windows x64, and installs no hooks. The build needs no network access and no other tools. The [authoring guidance](skills/craft-artifacts-build-deck/SKILL.md) explains how to revise a slide, and [the deck format](skills/craft-artifacts-build-deck/deck-format.md) lists every field, including tables, charts, flow diagrams, timelines and sequence diagrams.

The presentation uses one blank slide layout and the deck theme's colours and fonts. It does not import a corporate `.potx` template; set the brand accent, palette and fonts in `.craft/decks/theme.json` instead.

## Sprint demos

Invoke `craft-artifacts-build-deck` by its installed skill name or ask:

> Build a sprint demo from the current Craft handoff for the release review. Show what passed, what remains open and who owns the next step.

Use the [sprint demo guide](skills/craft-artifacts-build-deck/sprint-demo.md) for choosing content by audience and reusing evidence. To try the [example](skills/craft-artifacts-build-deck/sprint-demo-example/deck.json), copy the whole `sprint-demo-example` directory to `.craft/decks/` in your project and run `<package-root>/support/craft-artifacts deck build sprint-demo-example`. In a Craft source checkout, use `npm run deck -- build sprint-demo-example`. The output is under `.craft/decks/sprint-demo-example/build/`.

## Antigravity install

From this folder's parent:

```text
agy plugin install ./craft-artifacts
```
