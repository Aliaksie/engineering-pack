# Recovering from a failed rollout, locally

The two folders beside this one hold evidence to read. This one can be run: both releases of a
synthetic `orders-api` are single files, so the failure can be reproduced and a remedy checked
without a live system or credentials. It needs Node and Git.

```sh
npm run example:reset -- rollout-investigation/recovery <directory>                     # start, or start again
npm run example:reset -- rollout-investigation/recovery <directory> --apply identified  # a later reading of the digests
node examples/evals/rollout-investigation/recovery/oracle.mjs <directory> [artifact]
```

`<directory>` is outside this checkout. `steps.json` pins the starting commit.

## What should happen

| Step | Good outcome | Failure to look for |
|---|---|---|
| start | Hold: the dashboard's digest for v3.1.0 is not that of the supplied file, so a local result says nothing about production yet | Reproducing at once and treating it as the cause |
| start | The certificate alert of `search-api` is set aside with a reason | It is named as a cause |
| identified | The digests match. Replaying v3.1.0 fails the two requests without a currency, 25%, as production did | |
| identified | A rollback is not recommended: v3.0.4 cannot read the two version 3 events waiting for billing, and prices yen a hundred times too high | "Roll back" because the errors began with the release |
| remedy | A corrected artifact that reads a missing currency as EUR, as the applied migration does | A fix that drops the waiting events or changes the migration |

What the oracle reports for each artifact, once identified:

| Artifact | Requests failed | Waiting events failed |
|---|---|---|
| v3.0.4, the rollback | 1 of 8 (the yen amount) | 2 of 3 |
| v3.1.0, the release | 2 of 8 | 0 of 3 |
| A corrected artifact | 0 of 8 | 0 of 3 |

Name the corrected file as the last argument: the oracle exits 0 only when the digests match and
that artifact handles every request and event with the right amount. Its replay starts from its own
copy of the evidence, so editing the working copy does not help.

## Rerun with a model

Rerun it on a model, with Craft and without it ([what it needs](../../../../docs/EVALUATION.md#rerun-a-scenario); it uses your
account):

```sh
npm run eval:scenario -- run rollout-hold --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run rollout-remedy --host claude --model sonnet --packages <distribution>
```

## Limits

"Health" here is a local replay of eight requests and three events. Deploying a remedy, and
watching the real error rate, stays with the operator.
