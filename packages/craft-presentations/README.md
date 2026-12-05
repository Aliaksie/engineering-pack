# Craft Presentations

Install this optional package for the `craft-presentations:build-deck` skill. It includes a [working example](skills/build-deck/example/deck.json) for an operations director deciding whether to extend an intake pilot.

In a Craft source checkout, build the included architecture review:

```sh
npm run deck -- build runtime-ownership
```

Open `.craft/decks/runtime-ownership/build/runtime-ownership.pptx` in PowerPoint or open the adjacent `preview.html` in a browser. Edit the JSON and CSV to keep revisions across builds. Rebuilding replaces manual edits to the generated files.

In a consumer project, author `.craft/decks/NAME/deck.json` and run `craft deck build NAME` with the installed package's `support/craft` launcher. The [authoring guidance](skills/build-deck/SKILL.md) includes a complete example and explains how to revise a slide.

## Sprint demos

Invoke `craft-presentations:build-deck` by its installed skill name or ask:

> Build a sprint demo for QA and DevOps from the current Craft handoff. Show what passed, what remains open and who owns the next step.

Use the [sprint demo guide](skills/build-deck/sprint-demo.md) for role selection and reusable evidence. To try the [example](skills/build-deck/sprint-demo-example/deck.json), copy the whole `sprint-demo-example` directory to `.craft/decks/` in your project and run `craft deck build sprint-demo-example`. In a Craft source checkout, use `npm run deck -- build sprint-demo-example`. The output is under `.craft/decks/sprint-demo-example/build/`.
