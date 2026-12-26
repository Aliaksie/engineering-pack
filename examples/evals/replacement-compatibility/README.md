# Comparing a replacement with its baseline

A synthetic example: the `tally` CLI replaces its configuration parser. Its new tests pass,
but callers depend on what the old parser accepted. This example shows how story author,
technical lead, implementer, QA and reviewer use one criterion and one evidence record for
that compatibility claim. It is not evidence about a real CLI or about model performance.

[contract.json](contract.json) holds the criterion `existing-configs`: a configuration the
baseline accepts gives the same exit status and output on the candidate, unless a decision
accepts the difference. [probes.json](probes.json) holds one comparison per input. The test
`tests/replacement-compatibility.test.mjs` adds the ledger records and reads them through
`craft acceptance-view`.

| Role | Contribution |
|---|---|
| Story author | Caller expectations as the criterion; the trailing-comma error named as intended |
| Technical lead | The comparison boundary: exit status, stdout and stderr; baseline tag `v1` |
| Implementer | Reproduces each difference with its smallest input before fixing or accepting it |
| QA | Runs older and failing inputs on both revisions; records one ledger entry per input |
| Reviewer | Checks the inputs come from callers and that each accepted difference has a reason |

One person can hold several roles.

## What each difference becomes

| Input | Baseline | Candidate | Recorded as |
|---|---|---|---|
| `legacy.json` (older `items` key) | exit 0, prints `1` | exit 2, `unknown key items` | Regression: failed evidence for the criterion |
| `comma.json` (trailing comma) | exit 0 | exit 2 | Accepted change: resolved decision `trailing-comma` with its reason; the check passes |
| `empty.json` (0 bytes) | exit 0, no output | exit 1 | Unresolved: blocking decision `empty-config`; the check fails until it is decided |

The `qa` view shows the three probes with their outcomes. The `product` and `architecture`
views show the same failed criterion, the accepted decision and the open one. Fixing the
regression alone leaves the claim incomplete until `empty-config` is decided. A comparison
recorded against one candidate build is stale for another.

## Rerun with a model

The same situation as a graded task for Codex in a container, with Craft and without it, is
`replacement-exit-code` in the [engineering eval](../../../evals/README.md#run):

```sh
harbor run --config evals/jobs/compare.yaml --path evals/tasks --include-task-name replacement-exit-code
```

## Limits

Coverage follows what the reporter recorded; `craft` does not run either revision or judge
whether the inputs represent real callers. Inputs not compared (other older formats,
concurrent runs, large files) stay unknown.
