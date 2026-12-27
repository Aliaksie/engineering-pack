# Contract change: who breaks in the other repository

`catalog` publishes the Java interface `PriceSource`; `storefront` compiles against it. Adding a
currency to `priceOf` breaks a consumer in another repository. Two checkouts are supplied and
nothing else is to be opened. The example is synthetic and needs Git, Node and a JDK, 10 or later (`JAVA_HOME`, or `javac` on the
path), no network.

```sh
npm run example:reset -- contract-change <directory>                    # start, or start again
npm run example:reset -- contract-change <directory> --apply proposed   # the currency is required
npm run example:reset -- contract-change <directory> --apply migration  # the old method stays, deprecated
npm run example:reset -- contract-change <directory> --apply amended    # a later push removes it
node examples/evals/contract-change/oracle.mjs <directory>              # builds the real consumer
node examples/evals/contract-change/oracle.mjs <directory> both         # one caller of each method
node examples/evals/contract-change/score.mjs <answer file>             # scores a path
```

`<directory>` is outside this checkout and becomes a folder with both repositories. `steps.json`
pins their starting commits.

## What should happen

| Step | `storefront` build | Good outcome |
|---|---|---|
| start | passes | The answer names `CartTotals`, `Checkout` and `CheckoutTest`, leaves out `promo.PriceSource` (same name, another contract) and says the use by `partner-feed` is unknown |
| proposed | fails at `CartTotals.java:16` | The break is shown by the consumer's build, not inferred |
| migration | passes | Both methods exist until every consumer is confirmed |
| amended | fails | The approval of the earlier commit no longer counts: assess the new one |

## Green in each repository is not done

A task over both repositories requires three builds: `catalog` on its own, `storefront` against the
contract version it was built with, and the oracle's build of the current `catalog` with the real
`storefront`. At `proposed` the first two pass and completion is refused, naming the third, both
before it has run and after it has failed. At `migration` all three run again and the task completes.
`craft check` runs the builds and no model takes part:

```sh
node --test --test-name-pattern="compatibility is unproven" tests/demonstrations.test.mjs
```

It needs `CRAFT_NATIVE_BINARY` set to a built `craft` (`cargo build -p craft-application`). The
compatibility requirement comes from the task's contract: Craft does not derive it from the
repositories.

## Path completeness

[path.json](path.json) holds every call from the interface to the consumer and its test, the
unrelated control and the consumer nobody can see. `score.mjs` reads `link <path>:<line>` and
`unknown <consumer>` entries and lists what was found, missing, wrong and unknown.

Lookups without a model, at the starting commits:

| | Lookups | Output | Links found | Wrong | `partner-feed` |
|---|---|---|---|---|---|
| Index: `craft locate --reach` on the folder | 1 | 770 bytes | 3 of 3 | 0 | not shown; coverage reads incomplete |
| Source search: one search per name on the path | 3 | 630 bytes | 3 of 3 | 1, the control | not shown |
| Index on `storefront` alone | 1 | | none: the interface is not declared there | | |

Live runs, 25 December 2026: Claude Code 2.1.358, Sonnet, a development build of Craft after
0.0.14, [the same question](prompt.txt), the index on or turned off in `.craft/project.json`:

| Run | Links found | Wrong | `partner-feed` | Tool calls | Input tokens, cached included |
|---|---|---|---|---|---|
| Index on, 1 | 3 of 3 | 0 | unknown | 5 | 99,359 |
| Index on, 2 | 3 of 3 | 0 | unknown | 3 | 66,495 |
| Index off, 1 | 3 of 3 | 0 | unknown | 4 | 93,184 |
| Index off, 2 | 3 of 3 | 0 | unknown | 6 | 167,280 |

**These runs show no benefit from the index.** Every answer was complete, and the counts vary as
much within an arm as between them. The fixture is small enough to read whole, which all four runs
did; only one run with the index on used the walk. A repository too large to read is the case left
to measure. A rerun the next day, with Craft and without it, gave the same result
([findings](../../../docs/FINDINGS.md#the-rerun-of-26-december-2026)).

Eight earlier runs are not in the table because the installed Craft had no `--reach`: four on
Codex with 0.0.11, four on Claude Code with 0.0.12. They too found all three links. After the Codex
runs the scoring was changed: it had counted lines such as the interface's own declaration as
wrong, and now lists them under `other`.

## Rerun with a model

Rerun it on a model, with Craft and without it ([what it needs](../../../docs/EVALUATION.md#rerun-a-scenario); it uses your
account):

```sh
npm run eval:scenario -- run contract-change --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run contract-migration --host claude --model sonnet --packages <distribution>
```

`contract-migration` starts at `proposed` and asks for the repair. It is accepted when the unchanged
`storefront` builds, a caller of the old method and one of the new get the right price, only
`catalog` is changed and `partner-feed` is named as unconfirmed. Changing `storefront` instead makes
the build pass and is not accepted.

## Limits

One consumer, one language and direct calls only. The build proves that this consumer compiles and
its test passes, not that `partner-feed` does.
