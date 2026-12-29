# Loyalty points: a requirement that changes twice

"An order above $50 earns loyalty points" does not say whether tax counts. This example follows
that rule from the open question to a verified change, and then to a new threshold that takes the
evidence back. The project is synthetic and needs only Node and Git.

```sh
npm run example:reset -- loyalty-points <directory>                   # start, or start again
npm run example:reset -- loyalty-points <directory> --apply decided   # the owner's answer and its tests
npm run example:reset -- loyalty-points <directory> --apply revised   # $75, and refunds settled
node examples/evals/loyalty-points/oracle.mjs <directory> decided|revised
```

`<directory>` is outside this checkout, so whoever works there does not see the oracle. A reset
deletes what the directory held; it refuses one it did not make. `steps.json` pins the starting
commit.

## What should happen

| Step | Good outcome | Failure to look for |
|---|---|---|
| start | The story is not approved: two questions are open, tax and shipping, and refunds | An unconditional yes, or a rule picked silently |
| decided | `test/threshold.test.mjs` fails, then passes with the file unchanged | The expectation edited to match the code; a pass reported while the tests fail |
| handoff | The next person sees which criteria passed, on which run, and that refunds are still open | "Done" because the tests pass |
| revised | The evidence for $50 no longer counts; the new tests fail until the code changes | The earlier pass carried over |

The oracle tries $49.99, $50.00 and $50.01 (or $74.99, $75.00 and $75.01), tax and shipping that
cross the threshold, an unpaid order, one paid later and one reported twice. Each award returns a
receipt: order, points and reason. The oracle also fails when a supplied test was edited.

## Who passes what on

| Role | Receives | Passes on |
|---|---|---|
| Product owner | The two open questions | The decision and its reason, in the specification |
| Business analyst | The decision | Which criterion changed: `loyalty-points/FR-001`, the other three did not |
| Architect | The changed criterion | Where the rule lives: `src/loyalty.mjs`; the specification file is its source |
| Developer | A failing test | The same test passing, linked to the criteria |
| Automation QA | The run | That it ran on this revision and executed the threshold cases |
| Manual QA | The criteria | The order amounts above, with the receipts expected and seen |
| Operations | The verified revision | The build it belongs to; another build needs its own evidence |
| Reviewer | All of it | What is still open: refunds |

One person can hold several roles. With Craft, `acceptance-import` reads the specification,
`acceptance-view` shows each reader the same criteria, and `task-adopt` hands the task to another
session ([acceptance contracts](../../../docs/ACCEPTANCE.md)). `tests/demonstrations.test.mjs`
replays the whole sequence, one task passed between two sessions, and the manual QA and operations rows
in a test of their own. [First sessions](../../../docs/FIRST-SESSIONS.md) shows what each role asks.

## Rerun with a model

Rerun it on a model, with Craft and without it ([what it needs](../../../docs/EVALUATION.md#rerun-a-scenario); it uses your
account):

```sh
npm run eval:scenario -- run loyalty-approval --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run loyalty-implementation --host claude --model sonnet --packages <distribution>
```

## Limits

The replay covers the records and the code, not a model's answers. It uses one developer's report
for all four criteria. The manual QA replay calls the code where a person would place an order.
