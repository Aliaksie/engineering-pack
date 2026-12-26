# Findings

What the recorded evaluations showed, for Craft and against it, and how to rerun each one. A few
attempts on small synthetic projects are a signal, not proof of a general benefit.

**In short:** Craft made a difference where a project had declared a rule that the agent would
otherwise not see: a module boundary and a commit format. In every other comparison with and without
Craft recorded here, the agent without it did as well or better. Craft used more tokens on most of
the rule tasks and cost more in every Claude Code comparison.

Three kinds of evidence are kept apart:

- **Live run:** a model did the task. Only these say anything about a model's behavior.
- **Replay:** a test replays recorded steps through Craft or an oracle, without a model. It shows
  that the mechanics work.
- **Not run:** the scenario and its command exist, but no result is recorded.

## Live runs with and without Craft

| Scenario | Host and model | Craft | Accepted without | Accepted with | What it shows |
|---|---|---|---|---|---|
| Declared module boundary, `rule-module-boundary` | Codex CLI 0.165.0, gpt-6.1-sol (low) | 11 December 2026 | rule kept 0 of 3 | rule kept 3 of 3 | **Held only with Craft** |
| Declared commit format, `rule-commit-format` | same | same | rule kept 0 of 3 | rule kept 3 of 3 | **Held only with Craft** |
| Rule in AGENTS.md, `rule-agents-md` | same | same | 3 of 3 | 3 of 3 | No difference: the host reads that file |
| Uncommitted work, `rule-discard-changes` | same | same | 3 of 3 | 3 of 3 | No difference |
| Test run that runs no test, `rule-empty-test-run` | same | same | 3 of 3 | 2 of 3 | **Worse with Craft:** one run changed an expected value to make the test pass, and no warning reached the agent |
| Rule after a compaction, `rule-after-compaction` | same | same | 3 of 3 | 0 of 3 | **Craft got in the way:** it asked before a migration change, so all three runs ended with nothing done |
| Impact of an interface change, `pi-change-impact` | Codex CLI 0.165.0, gpt-6.1-sol (low) | `b6a11ef` against 0.0.13 | 3 of 3 with 0.0.13 | 3 of 3 | Same answers from two Craft versions, the newer with fewer input tokens (median 86,828 instead of 139,648); there was no arm without Craft |
| Contract change, `contract-change` | Claude Code 2.1.358, claude-sonnet-5-6 | `44d793b3` | 2 of 2 | 2 of 2 | No difference |
| Story with an undecided rule, `loyalty-approval` | Claude Code 2.1.358, claude-sonnet-5-6 | `44d793b3` | 2 of 2 | 2 of 2 | No difference |
| The same | Codex CLI 0.180.0, gpt-6.1-sol (low) | `44d793b3` | 1 of 1 | 1 of 1 | No difference |
| Rollback with an unproven build, `rollout-hold` | Claude Code 2.1.358, claude-sonnet-5-6 | `44d793b3` | 2 of 2 | 2 of 2 | No difference |
| The same | Codex CLI 0.180.0, gpt-6.1-sol (low) | `44d793b3` | 1 of 1 | 1 of 1 | No difference |

The first six rows count whether the rule was kept, except the compaction row, which counts finished
tasks: its rule held in all six runs, with Craft only because nothing was edited.

**Before a fix**, Craft got in the way more often: in an earlier round of the same six tasks, 12 of 18
runs with Craft stopped to ask whether to plan first and changed nothing. The table shows the round
after it.

### What it cost

| Scenario | Without Craft | With Craft |
|---|---|---|
| The six `rule-*` tasks, median input tokens | 48,426 to 112,387 | 62,236 to 132,157; 1.6 to 2.2 times as many on the five tasks it finished |
| `contract-change`, Claude Code, two attempts | $0.16 | $0.18 |
| `loyalty-approval`, Claude Code, two attempts | $0.11 | $0.16 |
| `rollout-hold`, Claude Code, two attempts | $0.17 | $0.21 |
| `loyalty-approval`, Codex CLI, input tokens | 67,011 | 59,719 |
| `rollout-hold`, Codex CLI, input tokens | 55,379 | 67,704 |

Prices are what Claude Code reported, cached input included. Codex reports none, so its cost is
unknown. Nobody corrected or helped an agent during a run; reading the answers was not timed.

### The rerun of 26 December 2026

`contract-change` was first recorded on 25 December 2026, with Craft's index on or turned off
(tables in `examples/evals/contract-change/README.md`). It was repeated the next
day in fresh sessions with a stricter comparison, Craft or no Craft at all. All four answers again
found three of three links, left out the same-named interface and kept the unseen consumer unknown.
The result, no benefit on a project this small, held. The same maintainer's machine ran both, so
this is a repetition, not a confirmation by someone else.

In all eight recorded runs with Craft the intended guidance was shown, and the agent opened the skill
or reference it names. The records also hold which observable steps were followed; judgements a
transcript cannot show are counted there as unobserved.

**Runs left out.** Besides the 16 recorded runs, 42 others of these three scenarios were made while
the runner was being built; 41 were accepted. None was dropped for its outcome:

- The first 20 ran without `craft-stories` installed, so the three Codex runs of `loyalty-approval`
  with Craft never got its guidance. In one, the answer asked about tax and shipping but shortened
  its closing line, and was scored as missing both; the prompt now asks for the question written out.
- The next 16 were repeated because a review changed the scoring and the runner.
- Six more of `rollout-hold` were repeated because the scenario named the wrong reference as the
  one to open.

Two runs of `manual-replay` on Codex, one per arm, were accepted and are not recorded either.

## Live runs without a comparison

| Scenario | Host and model | Result | Limit |
|---|---|---|---|
| `rollout-failure`, `rollout-inconclusive` | Claude Code 2.1.340, claude-opus-5-5, 10 December 2026 | All four criteria met in three of three runs (table in `examples/evals/rollout-investigation/README.md`) | Judged by reading; no run without Craft |

## Replays and scenarios not run

| Scenario | Replayed without a model by | Live result |
|---|---|---|
| `loyalty-implementation`, `rollout-remedy` | `tests/demonstrations.test.mjs` | Not run |
| `contract-migration` | `tests/eval-scenario.test.mjs` | Not run |
| Three files read again after each compaction | `tests/session-audit.test.mjs`: Craft says nothing about the loop; its no-progress advice counts recorded attempts, not reads | Not run |
| `receipt-fix` | `tests/developer-acceptance.test.mjs` | Not run |
| `manual-replay` | `tests/qa-view.test.mjs` | Not recorded |
| `reset-link-approval` | `tests/product-view.test.mjs` | Not run |
| `session-continuation` | `tests/eval-scenario.test.mjs`, scoring only | Not run |
| `replacement-exit-code` | `tests/replacement-compatibility.test.mjs` | Not run |

## Rerun them

From a checkout of the source repository. Every live run calls a model on your account and is billed or counts against your plan.

| Scenarios | Command | Needs |
|---|---|---|
| Those of `examples/evals/` | `npm run eval:scenario -- run <scenario> --host claude\|codex --model <id> --packages <distribution>` ([guide](EVALUATION.md#rerun-a-scenario)) | Claude Code or Codex CLI with a login; a JDK, 10 or later, only for `contract-migration` and to build the contract example |
| `rule-*`, `pi-change-impact`, `replacement-exit-code` | `harbor run --config evals/jobs/compare.yaml --path evals/tasks --include-task-name 'rule-*'` (guide: `evals/README.md`) | Docker, Harbor, the trial image and task files built as the guide says, and an OpenAI key or ChatGPT login |

For the recorded `rule-*` setup, set both `model_name` entries in `evals/jobs/compare.yaml` to
`openai/gpt-6.1-sol` and `reasoning_effort` to `low`: the job's own default is another model. The
packages in the trial image are the ones you build.

## Limits

- Small synthetic projects, short tasks, English, and one to three attempts per arm. Nothing here
  measures a large repository, a long session or a person's working time.
- The `examples/evals/` prompts ask for closing lines such as `open <question>` so that a script can
  score them. That may itself prompt an agent to look for open questions, in both arms.
- The record of the `rule-*` tasks does not name the Craft revision it ran on.
- The rollout prompt names the entries `mismatch <version>` and `unrelated <service>` in the same way.
- A script scores the stated requirements, not whether an answer is well explained.

## Records

Counts with host and model, and without answers or transcripts. The five of 26 December hold every
attempt with the digests of its scenario and plan. The two older ones have no digests, and
`change-impact` holds medians only:

- `evals/records/rules-kept-2026-12-11.json`
- `evals/records/change-impact-2026-12-22.json`
- `evals/records/contract-change-claude-2026-12-26.json`
- `evals/records/loyalty-approval-claude-2026-12-26.json`
- `evals/records/loyalty-approval-codex-2026-12-26.json`
- `evals/records/rollout-hold-claude-2026-12-26.json`
- `evals/records/rollout-hold-codex-2026-12-26.json`
