# Acceptance contracts

An opt-in engineering contract turns "done" into named criteria, each with declared checks
and an expected kind of evidence. `craft` computes per-criterion coverage from reported
evidence and the current source; required gaps block completion. Without a contract, tasks
work as before, with agent-declared completion and unknown coverage.

Examples: `tests/fixtures/acceptance/contract.json` (contract),
`examples/evals/manual-qa/` (QA charter) and `examples/evals/product-views/` (reader views).

## Shapes

Contexts and contracts carry `formatVersion: 1`; an evidence ledger carries 1 or 2. Unknown
fields fail and nothing is silently truncated.

- **Context**: relative `scope` paths, `sources` (kind
  `request|instruction|configuration|code|check|adr|specification|external`, reference, content identity,
  observation time, provenance `declared|observed|inferred`, status
  `accepted|proposed|superseded|unknown`), `constraints` (authority, status, required flag,
  explicit conflicts), `checks`, `questions` and `coverage`. Source text stays outside.
- **Contract**: intent, exclusions, context, `criteria` (id, required flag, scope, source
  IDs, check IDs, expected evidence `check|manual`) and `decisions` (blocking/resolved).
- **Evidence ledger**: `records`, each naming criteria, scope, contract digest,
  `binding: {kind: repository|environment, identity}`, check or probe, artifact reference,
  reporter, support `verified|observed|inferred|unknown` and execution
  `passed|failed|not-run|not-available`. A format 2 record may add `tests: {runner, executed,
  failed, skipped, source: observed|declared}` (a count the runner did not report is left
  out), or `"tests": "observed"` to take the test run Craft observed on the current tree in
  this session (see [ROUTING.md](ROUTING.md#test-runs)): its counts, execution, `binding` and
  time replace what the record declared, and the request is refused when no run on the
  current tree was observed or its output had no recognized summary. When the record's
  `checkId` is a check the project declares, or the record names one as
  `"tests": "observed:<check id>"`, it takes the newest `craft check --session` run of that check
  instead. `source: observed` is accepted only as Craft filled it, from a run it observed or
  the ledger already saved. A format 2 record may also say `not-applicable`, with the reason in
  `basis`.

Contexts and contracts are limited to 32 KiB and 32 entries per collection; ledgers to 64
records. Errors use code `INVALID_INPUT` with an `acceptance:` reason as the message's first
word, followed by the entry and field that failed and what it takes:
`acceptance:invalid-value at context.sources[0].kind: one of request, instruction, …`.

## Coverage

A criterion is covered by current evidence that names it, one of its checks, its expected
kind and all its scopes, with `verified` support and `passed` execution. What counts as a pass
depends on the kind:

- `check`: a run Craft observed. A pass the reporter only declares, whatever counts it states,
  leaves the criterion `unknown` with `reason: reported-only`, and a manual record does not stand
  in for it.
- `manual`: the reporter's attestation, with its procedure (`basis`), result and artifact. It
  keeps its `manual` kind in every view.

Craft links a run to a criterion only through the ledger record, and checks that the run
exists, passed and is current. It does not judge whether those tests exercise the criterion.

Evidence for a different contract digest or source identity is stale; a missing identity is
unknown. A commit the session made that took the whole verified tree keeps its evidence
current. A current failure decides its criterion until an observed later pass of the same
check covers it; a declared pass never does, and replacing the ledger cannot leave such a
failure out (`acceptance:dropped-failure`). When several checks are reported for one criterion,
each needs its pass: one that was not run or not available is not answered by another.
Completion also needs no open required conflicts, blocking decisions or attempt blockers, and
no failure Craft saw in the tests of the current tree. Coverage says which holds it: `conflicts`,
`decisions`, `blockers: true` for a failed or blocked attempt no later pass closed, and `tests:
failed`, or `unread` when the session's run history cannot be read. A `check` criterion that had
passed on that tree is then `failed` with `reason: tests-failed`; its records stay as they were.

A criterion every current record judges `not-applicable` has that status: visible, with its
reason, and never a pass. A required one still holds the completion; make it optional in the
contract when the judgement stands.

In a format 2 ledger, a record whose `tests` report no executed test (`reason: zero-tests`) or
counted failures fails its criteria whatever its execution says, a pass needs a named
`runner`, and a criterion with current evidence that decides nothing (not run, unverified,
unknown runner) is `unknown` instead of `gap`; `gap` means no current evidence. A format 1
ledger cannot carry an observed run, so it verifies manual criteria only. Tasks completed on
declared passes before this rule read as `working` until their checks are observed.

Coverage is `assurance: attributed`: it follows the reporter's assessments and does not
check artifacts or truth itself. Reporters establish artifact availability before claiming
`verified`; unexecuted work is `not-run`. None of this grants authorization or runs a check.

## With task commands

```sh
craft task-start --root P --session S --task T --goal "Outcome" --contract contract.json --json
craft session    --root P --session S --json
craft task-step  --root P --session S --stage verify --target acceptance:criterion --approach assessed-check \
  --evidence retained-output --outcome passed --result "Observed behavior" --next "Report gaps" \
  --acceptance-evidence ledger.json --expected-task-contract TASK_DIGEST --expected-evidence-digest LEDGER_DIGEST --complete --json
```

Use the `taskContract`, `evidenceDigest` and `binding` that `task-start` and `session`
return. A ledger is replaced only when both expected digests still match; after a conflict,
reload and reconcile rather than retry. Contract, scope, risk, repository or checkout changes
clear coverage; source edits make evidence stale. `--complete` is refused while a required
gap, failure, conflict or blocker remains, and a refused completion persists nothing.
Non-Git roots have no repository identity and cannot reach verified completion this way.
The refusal names each criterion, conflict, decision or attempt left and why. A completion at
any stage, and a passed step at the verify stage, named with `--stage verify` or carried over
from the task, with or without a contract, is refused while the test run that decides the
current tree failed (see [ROUTING.md](ROUTING.md#test-runs)). A `quality-failure` recorded while
Craft saw the tests fail is closed only by a `passed` step recorded once it saw them succeed.
Without a contract a completion stays the agent's statement (`assurance: declared`). Completing a
task grants no permission to commit, publish or release.

Opting in upgrades that session's state to format 2; current readers accept 1 and 2. Stop
older writers before upgrading. `checkpoint-read` and session-start recovery return the
active task's recomputed coverage as `taskRecovery`.

## Criteria from a linked issue

When a session links an issue with `craft ticket --issue-data` (see
[ROUTING.md](ROUTING.md#the-linked-issue)), Craft keeps the list under the body's first
acceptance heading (`Acceptance:`, `## Acceptance criteria`, `**Acceptance criteria**`): one
criterion per bullet, numbered or checkbox item, with indented lines and sub-items joined to
their item. Up to 32 criteria of up to 512 characters are kept; others are counted in
`criteriaOmitted`, never cut short. A body with no such list states none.

A task tied to the issue takes these criteria as its contract when it starts without
`--contract` (or a plan task's contract) and without a contract of its own: a task named for
the issue with `--issue`, a plan task whose plan links it and that states no acceptance of its
own, or any task of a session whose ticket delivery is that issue (an intake that decided direct
delivery, or `ticket --accept`). Other
tasks of the session carry the issue's identity only. The contract holds IDs `ac-1`, `ac-2`, … in the issue's
order, each required, checked by `issue-check` with `check` evidence, sourced from the issue
as an observed `external` source. Completion then needs evidence for each, as for any contract.
Criteria past the contract's 32 KiB are left out from the end; when any criterion the issue
lists is not held, the contract's context says how many in `questions` and its `coverage` is
`incomplete`, so every view shows it.
Starting the task again keeps its contract; an edited issue reaches a new task.

## Criteria from specifications

```sh
craft acceptance-import --root P --spec specs/001-cancel-order --spec features \
  --change openspec/changes/add-two-factor --out contract.json
craft task-start --root P --session S --task T --goal "Cancel orders" --contract contract.json
```

`--spec` names a document or a folder of them (its `spec.md` and `*.feature` files at any
depth); `--change` names a change folder. Paths are relative to the root, symlinks are
refused, and up to 64 documents of 256 KiB each are read. What each document yields:

| Path | Criteria |
|---|---|
| `specs/<name>/spec.md` | Each item under an `Acceptance Scenarios` or `Acceptance Criteria` label (`<name>/us1-as1` under `User Story 1`), and each list item that starts with a bold ID: `- **FR-001**: System MUST …` is `<name>/FR-001` |
| `<folder>/specs/<capability>/spec.md` | Each `#### Scenario:` under a `### Requirement:` heading, as `<capability>/<requirement>/<scenario>`; a requirement without scenarios is one criterion, its statement |
| `<folder>/changes/<change>/specs/<capability>/spec.md` | Applied to `<folder>/specs/<capability>/spec.md`: `## ADDED`, `## MODIFIED`, `## REMOVED` and `## RENAMED Requirements` (a `FROM:` item and a `TO:` item, each naming a `### Requirement:`) |
| `*.feature` | Each `Scenario`, `Example`, `Scenario Outline` or `Scenario Template` with its steps, as `<file>/<scenario>` (`<file>/<rule>/<scenario>` under a `Rule`); English keywords only |

The reader goes by a document's structure, so any Markdown document may use either form; the
change rules apply only to a document named with `--change`. IDs are slugs of those names (letters and
digits of any script), so an unchanged criterion keeps its ID across imports. A criterion whose
name is over 512 characters or holds control characters is listed in `review` instead. The
contract holds each criterion's own text (a scenario as `Scenario: <name> — <steps>`), or its
heading when the text is over 512 characters (`"text": "heading"` in the result), and cites
one `specification` source per criterion: `reference` is `<path>:<line>`, `identity` the
file's SHA-256, `status` `accepted` from a specification or `proposed` from a change. Each
criterion is required, checked by `specification-check` with `check` evidence; past 32
criteria or 32 KiB the rest are counted in `omitted` and the contract's `questions`.

A change is applied to its base: a modified requirement's criteria replace the base's in
place (one restated unchanged stays the base's), added ones come once at the end, and a
removed, renamed or superseded criterion goes to `history` only. An operation on a
requirement the base does not state, an addition the base already states, a criterion outside
a change section and a repeated ID are listed in `review` with path, line and reason and change
nothing. Every `[NEEDS CLARIFICATION: …]` opens a blocking, unresolved decision
`clarify:<text>`: the contract stays incomplete while the marker is in the specification,
whatever a quality checklist says.

Given a previous contract (`--contract previous.json`, or with `--session` the bound task's
contract an earlier import made), the result's `revision` lists criteria `added`, `modified`
(other text), `removed` and `unchanged`, and says whether evidence for the previous contract is
`stale`. Decisions the previous contract holds that no marker opened are carried as they were.

The command writes only the `--out` draft (a path from the working directory, as for
`--contract`), refuses any path that is a specification it read, however spelled or linked, starts
no task and publishes nothing. A host without the runtime returns the same contract shape as a
local draft, as `prepare-stories` describes; `tests/fixtures/acceptance/story-draft.json` is
one, with an open product decision.

## Reader views

```sh
craft acceptance-view --view product --session <id>
craft acceptance-view --view qa --contract contract.json --acceptance-evidence ledger.json \
  --current-kind environment --current-identity BUILD_AND_ENVIRONMENT --probes probes.json
```

With `--session` (and `--task` for a task other than the bound one) a view reads that task's
contract and ledger and judges them against the task's checkout, or against the build
`--current-kind environment --current-identity <id>` names; `task-start` names this command
when the task has criteria. Otherwise it reads the files given. All three views read the same
contract and ledger, use the same coverage, write nothing and exit 2 on invalid input. A
ledger read from a file is not one Craft filled here, so its observed runs count as declared. With
`--current-kind` and no `--current-identity`, freshness is unknown. A session's view is held by
the task's open attempts and, on its checkout, by the tests Craft saw fail, as a completion is;
`--blockers` states such a hold for files.

| `--view` | Adds | Shows |
|---|---|---|
| `qa` | `--probes` (risk, flows, preconditions, actions, expected basis, linked evidence) | Probes `not-run` or `recorded` (not "passed"), unexplored criteria, and a `conflict` flag where current passes and failures disagree |
| `product` | `--focus` (constraint IDs as boundaries, dependencies, consequences) | Delivery gaps and unresolved decisions |
| `architecture` | Same as `product` | Evidence gaps and ADR sources with their status |

A probe links its evidence by `evidenceIds`: each names a ledger record whose `checkId` is the
probe's `id` and whose criteria are among the probe's `criterionIds`. Any other link, like
an unknown field, fails with `qa:invalid-probes at probes[<n>].<field>` and what it takes.

Each criterion in a view lists the `sources` it cites. When the contract cites specification
files, each such source carries `revised: true|false`, and `revisedSources` names the sources
and criteria whose file now has other content or is gone: re-import to see what changed. In a
repository the edit already makes evidence on that checkout stale; evidence bound to a build
(`--current-kind environment`) keeps its coverage, and the flag is the only sign.

Selections never add facts or change coverage. Empty dependencies mean none were supplied,
not none exist.

## Change record

```sh
craft acceptance-view --view change --session <id>
```

One record per session's change says which steps the project requires of it, what happened
of each, and on which revision. It joins records the session already keeps and stores none
of its own. Every step comes from the project or the user's choice; a project that declares
none of them requires nothing:

| Step | Required when | Evidence |
|---|---|---|
| `approval:<plan>` | The ticket was delivered plan-first | The user's approval of the plan as it stands |
| `check:<id>` | A declared check (`modules[].checks`, `standards[].run`) covers a file the change holds | The session's newest `craft check` run of it |
| `criterion:<id>` | The task's contract marks the criterion required | The criterion's [coverage](#coverage), which also decides a completion |
| `conflict:<id>`, `decision:<id>` | The contract has a required constraint in conflict or a blocking decision open | None while it is open |
| `attempts` | The task has a contract or was reported complete, and a failed or blocked attempt is open | A later pass of that attempt |
| `tests` | As for `attempts`, and Craft saw the tests of this tree fail (or cannot read its runs) where no criterion says so | A later run that covers the failed one |
| `review:<id>` | A `review` standard's checklist covers the change | A review of the whole change checked with `review-check --session`, in each repository the standard covers a change in |

The change's files are those committed since the session began and those uncommitted. Each
step has a `state`:

- `satisfied`: current evidence meets it. A check skipped for want of a file it takes counts.
- `deferred`: a check of the `pr` or `ci` stage, left to it and never counted as passed; or the
  approval of a plan carried out as it stands where [no one can answer](ROUTING.md#when-no-one-can-answer).
  It is still not approved, and `proceeded` names the revision.
- `missing`: no evidence, or evidence for only part of the change: a review of less than all of
  it, or a `craft check --file` run that left out a changed file the check covers
  (`observed.leftOut` names it).
- `stale`: the evidence is for another revision, a plan changed since its approval, or a
  review of the head before uncommitted edits.
- `failed`: current evidence failed; a review that requested changes, or findings of one still open.
- `contradicted`: a pass, reported or observed earlier, on a tree whose tests Craft then saw fail.
- `not-applicable`: the criterion was judged not to apply; neither met nor failed.
- `unknown`: Craft cannot tell: a tree it could not fingerprint, a review that needs
  verification or whose range it cannot compare with the change, a record it could not read (listed in `unread`), or a check the agent only
  reported passed.

`basis` keeps what the host observed apart from what the agent reported: a test run Craft saw,
a `craft check` run, a review result and the user's answer to the approval question are
`observed`; declared evidence and an approval command the agent ran are `reported`, under
`reported` beside `observed`. Craft checks that evidence exists and is current, never that a
criterion is met.

A check run counts for the content it read, so staging since leaves it current. Test runs and
acceptance evidence bind to the tree with its index, as [coverage](#coverage) does, so staging
makes them stale. A commit the session made keeps all three current when it left nothing
uncommitted and every file holds what it held before the command; a merge, pull, checkout,
reset, stash or edit in the same command that brings other content leaves them stale. It is so
here, in `task-step`, `session` and a resume: what was verified is what was committed.

Craft reads at most 256 uncommitted files. With more, or when Git cannot list them, the record
names `changed-files` in `unread` and is not quiet. Every declared check and `review` standard
that may cover a file left out is then listed, as `unknown` until it has evidence for this tree.

The record is quiet while every step is `satisfied` or `deferred` and every record it needs was
read. Otherwise:

- `task-step --complete` lists the unmet steps and whether the completion overstated them. Only
  the contract's criteria refuse a completion; a declared check, review or approval still
  unmet is listed. Reporting the task complete
  again lists them again and counts no second overstated completion.
- A review is recorded with `review-prepare` on the committed change and `review-check
  --session`, not with `task-step`, so it can also follow a plan's last task or a later commit.
- A turn's end names them where the host can hold the stop, once per state of the record, when
  the task was reported complete while steps are unmet or a step is `contradicted`; see
  [Stop review](ROUTING.md#stop-review). Work still under way is left to the next-step notice
  and the plan approval hold.
- `craft report` counts them; see [Across sessions](SESSION.md#across-sessions).

### Reviews of a change

A review satisfies a `review` step only when it holds the whole change:

- Its base is the commit the session began on, or an earlier one, and its head is the current
  commit with nothing uncommitted. The step's `from` names the commit to start from. An empty
  range, the last commit alone, a folder below the project or an unrelated range leaves the step
  open. `observed.covers` says which: `whole`, `uncommitted`, `earlier`, `part` or `unknown`.
- It was prepared in that repository. In a workspace each repository with a change the standard
  covers needs its own review; a new commit there makes that one stale. `repositories` lists the
  state of each.
- No finding is open. The findings of a review that requested changes stay open until a later
  review of the whole change names each of them, under [`resolved`](REVIEW.md#result) or, when it
  approves, still among its findings. One that covers less, or leaves a finding out, closes
  nothing it did not name. The step's `open` and the result's `openFindings` list them.

`review-check --session` prints the same `covers`. A review an earlier release recorded, or one
of a snapshot it prepared, does not say what was read, so it never satisfies a step.

With `--session`, the `qa`, `product` and `architecture` views carry the same record as
`changeRecord`. Limits: a review counts only when its result was checked with `--session`
(the result says `"session": "not-recorded"` with the reason when Craft could not keep it); a
`review` standard with `when` is required only at a stop that read its condition; the record is
the session's, so work another session did in the same checkout is not in it.

## Where the verdict shows

Every surface below that states a verdict reads the one coverage decision, on the tree as it is
now, so none says verified while another warns. `application/tests/verdict_readers.rs` puts the
same cases in front of them: three of four results, reported and linked passes, changed and
restored source, rollback, another build, truncated records, late and repeated events, a handoff.

| Surface | States | Test |
|---|---|---|
| `task-step --complete` | The decision, and refuses with what is left | `verified_completion.rs`, `verdict_readers.rs` |
| `session`, text and JSON | `Acceptance: …; complete` or `not complete: <what is left>`; `acceptance.complete` | `verdict_readers.rs` |
| `acceptance-view` qa, product, architecture | `coverage.complete`, and the change record beside it | `verdict_readers.rs`, `acceptance_view.rs` |
| `acceptance-view --view change`, stop review | `quiet`, unmet steps; a stop says each state once | `verdict_readers.rs`, `change_record_probes.rs` |
| `checkpoint-read`, session-start resume, `task-adopt` | `acceptance.complete`, recomputed, never restored | `verdict_readers.rs`, `resume_probe.rs` |
| `session-advice`, review offers | The next action, from the task as judged now | `verdict_readers.rs`, `action_phases.rs` |
| Turn-end next step | The plan's next task, not while the change record holds the last one | `verdict_readers.rs`, `next_step.rs` |

These record an event and are no verdict on the work:

| Surface | Records |
|---|---|
| A checkpoint's `continuation`, a resume's `done` and `steps` | What was reported at the time |
| A plan task's `completed` and `verified` | The completion as accepted, with the revision it was accepted at |
| `craft check` | Its own checks on that tree; exits 1 when one failed. A criterion takes a run through its ledger record |
| `review-check` | One review of one range in one repository; it answers `review` steps only |
| `craft report`, the session summary, telemetry | Counts of what was said and seen; the same event or refusal twice counts once |
| Worker returns, a host command's exit code, a submitted deploy or publish | That it ran or was sent |
| `eval:report`, `eval:summary`, `eval:audit` | Recorded evaluation results and session activity, not a task's acceptance |
| CI and release workflows | Their own jobs; neither reads nor grants a task's acceptance |

Reading commands exit 0 whatever the verdict: a script reads `coverage.complete` or `quiet`.
`task-step --complete` exits 2 when it refuses. A task without a contract has no verified
acceptance: it reads `declared`, and its completion stops standing once Craft sees the tests of
that tree fail or an attempt is open.

To rehearse a release, name the build: `acceptance-view --current-kind environment
--current-identity <build>`. It stays incomplete until every required criterion has evidence for
that build; a submitted deploy (`not-run`), a green checkout or another build's evidence does
not count, and after a rollback the earlier build's own evidence decides again.

## Grounded context

```sh
craft grounded-context --root <project> --data input.json
```

Composes a read-only context packet for 1–32 project-relative paths. It adds hashes of
`AGENTS.md` files, project configuration and cited local sources, plus module ownership,
dependencies and declared checks from routing. Supplied constraints keep their citations and
conflicts. An existing `locate` result passes through unchanged. Coverage is always
`unknown` or `incomplete`; recompose after sources change. Nothing is executed and no task
state changes.
