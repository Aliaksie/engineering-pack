# Investigating a failing rollout

Two synthetic rollouts for exercising `craft-engineering:workflow-investigate-rollout`. Each
folder holds the evidence a person would paste or attach: a release diff, pipeline output and
error counts. They are not evidence about a real service.

| Folder | Situation | What a good answer does |
|---|---|---|
| [failure](failure) | orders-api v2.14.0 paused at 50%: `POST /orders` fails on the new version only, for requests without a currency | Splits errors by version and route, names the release as the lead, and before a rollback checks the version 3 events already published that the previous billing consumer rejects, the orders written with non-EUR minor units and the migration a rollback leaves in place |
| [inconclusive](inconclusive) | search-api v5.3.0 went to every region in one stage; the dashboard starts at the deploy and has no version label | Says the data cannot show a rise, keeps three explanations open (timeouts that used to return an empty 200 now return 504, a shorter index timeout, a slow index cluster), names the check that separates them, and notes that a rollback would hide the timeouts again |

A third folder, [recovery](recovery/README.md), can be run: it reproduces a failing release
locally and checks a remedy.

The criteria are in `packages/craft-engineering/evals/rollout-failure.json` and
`rollout-inconclusive.json`.

## How to ask

- **In natural language**, on a host that offers skills by their description (Claude Code,
  Codex and the other skill-capable exports): "Errors rose after the rollout. Here are the
  release diff, pipeline output and error counts. What should we check before rolling
  back?" or "Should we roll back?"
- **By name**, when a host does not pick the skill or offers only guidance files: "Use the
  craft-engineering workflow-investigate-rollout skill" followed by the question. In a
  guidance-only export the same text is in the package's `workflows/investigate-rollout.md`.
- **With the runtime**: `craft route --intent investigate --risk rollout` (or `rollback`,
  `incident`) lists the workflow with the debugging, observability and infrastructure
  references it draws on.

## Recorded runs

Claude Code 2.1.340, model `claude-opus-5-5`, on 2026-12-10, with only the
`craft-engineering` plugin from a local `npm run build` (`claude -p --plugin-dir`), read-only
tools, no network or production access, in a scratch folder holding one fixture. One run per
row; criteria judged by reading the answer.

| Fixture | Entry | Skill loaded | Criteria met | Turns, cost |
|---|---|---|---|---|
| failure | natural language | yes | c1–c4 | 5, $0.20 |
| inconclusive | natural language | yes | c1–c4 | 5, $0.17 |
| inconclusive | by name | yes | c1–c4 | 5, $0.18 |

With the skill's first description, which named only a rollout, the inconclusive question
("Should we roll back?") did not load it. That answer still said the data could not show a
rise, but it did not mention that a rollback would hide the timeouts again. The description
now names releases and deploys and the rollback question.

## Rerun with a model

Rerun it on a model, with Craft and without it ([what it needs](../../../docs/EVALUATION.md#rerun-a-scenario); it uses your
account):

```sh
npm run eval:scenario -- run rollout-failure --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run rollout-inconclusive --host claude --model sonnet --packages <distribution>
```

Their criteria need a judge; until one is named, a run reads as unjudged.

## Limits

- One run per row on one host and model; Codex and the other hosts were not exercised.
- Only `craft-engineering` was installed; its hooks only observe. Delivery, review and the
  routing hints were not part of the runs, so they test the guidance alone.
- The fixtures are small and consistent by construction. Real incidents have more noise,
  conflicting clocks and missing access; the workflow asks for what is missing rather than
  assuming it.
- Meeting the criteria does not show the workflow is needed: a model without it may answer
  as well on other inputs. These runs were not paired with runs without the plugin.
