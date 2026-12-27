# Sessions

`craft` keeps a small private record per host session: the active task, its acceptance
receipts, a continuation checkpoint and activity counters. From these and fresh host
observations it recommends the next step. It never compacts, resets, switches models,
starts workers or runs anything on its own. Unknown observations stay unknown.

Commands print compact receipts; `--json` or `--verbose` returns the full result. Every
command and its options are listed by `craft <command> --help`.

## Task lifecycle

```sh
craft task-start --root <project> --session <host-id> --task fix-value --goal "Correct the value" --file src/value.mjs
craft locate     --root <project> --session <host-id> --term SymbolValue
craft task-step  --root <project> --session <host-id> --stage implement --target acceptance:value \
  --approach bounded-fix --evidence checks/value-1 --outcome passed --result "Value corrected" --next "Verify acceptance"
craft task-decide --root <project> --session <host-id> --decision "Round half to even" --by user \
  --why "Matches the ledger" --rejected "Round half up"
craft session    --root <project> --session <host-id>
```

- `task-start` binds one active task to the session, routes guidance and snapshots the
  checkout. Repeat it with the same id to change stage or files; use a new id for a new
  outcome. Changing branch, stage, files or risks invalidates earlier acceptance.
- With `--session`, `route`, `locate`, `context-report`, `session`, `session-attempt` and
  `checkpoint-save` adopt the bound task. One-off work needs no task.
- `task-step` records an agent-declared receipt: target, approach, evidence reference,
  outcome, result and next step; a completed task (`--complete`) needs no next step. Outcomes are `passed`, `quality-failure`,
  `permission-denied`, `tool-unavailable`, `blocked` and `prerequisite-resolved`. `craft`
  does not read or judge the evidence; shell success never creates a receipt.
- `--complete` declares accepted completion and is refused while a failure or blocker is
  open. Source edits invalidate stored completion and verification.
- After really fixing a permission or tool problem, record `prerequisite-resolved` for the
  same target. It reopens work; it does not pass acceptance.
- `task-decide` records a choice later work depends on: `--decision`, `--by user|agent`,
  optional `--why`, up to four `--rejected` alternatives, each 1..512 characters. It records
  on the bound task, or on the session while none is bound ([decisions without a bound
  task](#decisions-without-a-bound-task)), and keeps up to 32 decisions per task (`d1`, `d2`,
  ...); one more is refused, not dropped. `--supersedes dN` replaces a decision: it stays in
  the record, marked `supersededBy`, but is no longer shown on resume; a superseded decision
  cannot be superseded again. A user decision records what the user said and grants no
  authorization. `task-decision` is different: it answers an [offer](#recommendations-for-review-delegation-and-compaction).

### Decisions without a bound task

A decision needs no prior binding. While no task is bound, `task-decide` records it on the
session (`decisions.json`), with the same fields, ids and limits as a task's. A session has a
task implicitly from its first change of the repository: the first file an edit tool writes,
or a shell command names as written (`>`, `tee`, `cp`, `mv` and the like), reported by the
host's after-tool hook while no task is bound. The file must be in the repository and not
ignored by Git, and the request in force must be one that changes code: reads, searches, an
answer, or a story, plan, ADR or review document start none. The implicit task names that
first file and how it was written. It is not a binding: it routes nothing, claims no
acceptance, and changes neither the work intake nor the commit gate.

When a task is bound explicitly (`task-start`, `task-adopt`), the session's decisions move
into it in their order: ids continue the task's numbering and `--supersedes` references
follow. They move all together or not at all: when the task cannot hold them all within its
32, they stay with the session and the receipt says so. Each decision is then shown once,
on the task it now belongs to.

When the user states a decision ("let's go with …", "we decided …", a line that opens with
`decision:`, "use X instead of Y"), the prompt hint cues the agent to record it with the `task-decide` command
for the session. The phrases are a fixed list read in the user's own words, outside fenced
blocks, quoted lines and relayed reports; a question gets no cue. Hosts whose prompt hooks
cannot add context (Cursor) get no cue; the command works there all the same.

`craft session` lists the current decisions one line each under `Decisions`, the bound
task's or, while none is bound, the session's with its implicit task (`decisions` in
`--json`). Decisions the session holds that the bound task does not (more than it could
take over, or recorded while its binding was for another checkout) are listed after them
(`decisions.session`). When the context is rebuilt (compaction, resume), the session's own
decisions come back after the kept rules, beside a bound task's resume. The implicit task
does not start on a file Git could not say it ignores.

### Kept rules

A rule the user states for the repository, not one task, is kept with one command and comes
back until the user drops it:

```sh
craft keep-rule --root <project> --text "Never touch the migrations"
craft keep-rule --root <project> --list
craft keep-rule --root <project> --drop r1
```

The repository keeps up to 16 rules of 4096 bytes together; one more is refused, not dropped.
Every worktree of the repository shares them. When a session starts, resumes, compacts or
clears, hooks that can add context restate the kept rules first ([unless a resumed session
still holds them](#session-identity-and-handoff)), then the check and review
standards of the session's scope even when no task is bound. A host that reports no event
after compaction restates them at its next prompt or tool result. A session started by
`/clear` gets the scope standards of the session it replaced but not its task. The host does
not say which session that was, so Craft takes the same host's most recently active other
session in the worktree: with two sessions of one host open in the same worktree, a cleared
one may get the other's standards. Kept rules grant no authorization.

### Session identity and handoff

When a session starts or its context is restored, hooks that can add context begin with the
session line: `{"id": <host session id>, "task": <bound task or null>}`. Use that id as
`--session`; without it, work without a task rather than inventing one.

A session reopened on Claude Code or Codex still holds the conversation it had, hook context
included. Its start then gives only what differs from the text the session last received: a
changed service map, kept rule, session decision or standard, or a checkpoint whose tree has
moved since. A checkpoint of an unchanged tree is left out with the test status it would carry:
the conversation holds that run. A bound task's records are always given. Craft compares short
hashes in `delivered.json`; the text is not stored. A part the output ceiling cut or left out
counts as not received. Everything is given again after a compaction or `/clear`, when the host
names no known start source, when the record is missing or unreadable (also with
`routing.sessionRecords: false`), and on the other hosts, where it has not been checked that a
resume keeps hook context.

All task records belong to one session. A new session (a new conversation, `/clear`, or after
"checkpoint, then new session") starts without a task. If it starts without one and
checkpoints are enabled, the session line also lists up to three unfinished tasks of earlier
sessions in the same worktree and checkout, newest first: those changed within 14 days and
not completed. Only the most recent record of a task counts, so a task completed in a later
session is not offered again. Adopt one only when the user's request continues it:

```sh
craft task-adopt --root <project> --session <new-id> --from <from>
```

Adoption copies the task record and its checkpoint into the new session and binds the task
there; the earlier session's records are not changed. The result shows the task as current
source sees it and compares the checkpoint with the current tree: evidence for changed
source must be rechecked. It includes the task's [resume](#checkpoint-and-recovery); the text
receipt prints its goal, done, state or open result, current decisions and next step. Worker
and host-control records stay with the earlier session and the native work they describe
(`notCarried`). Adoption never renews authorization and never
replaces another task bound to the session or its checkpoint. Repeating it is harmless. The test
runs the earlier session observed come along, so evidence taken from them keeps its worth and a
failure it saw still holds the task.

### Work plans

A plan belongs to a work item (a feature, a tracker issue, a backlog item), not to a
session: one goal and up to 64 tasks with dependencies, worked on across sessions. Simple
work needs none; create one when the work is multi-step, likely to span sessions, delegated,
or the user asks for it.

```sh
craft plan-create --root <project> --plan checkout-retry --goal "Retry failed checkouts"   --reference tracker:PROJ-123 --data tasks.json      # {"tasks": [{"id": "a", "goal": "...", "dependsOn": []}]}
craft task-start  --root <project> --session <host-id> --plan checkout-retry --task a
craft plan        --root <project> --plan checkout-retry
craft plan-update --root <project> --plan checkout-retry --expected-revision 3 --data changes.json
```

- Task states are fixed: `pending`, `running`, `verifying`, `completed`, `blocked`,
  `failed`, `abandoned`. A pending task whose dependencies are all completed is shown as
  `ready`; readiness is derived, never stored.
- `task-start --plan P --task T` takes the goal, files and repositories from the plan task
  and claims it: a ready task starts `running` in this session. A task that is not ready, or
  that another session holds, is refused.
- `task-step` advances the plan task held by its session: the `verify` stage makes it
  `verifying`, a blocker `blocked`, `--complete` `completed`; a failed check or a resolved
  prerequisite keeps it `running` until the session's attempt budget is spent, which makes
  it `failed` and releases it. Result, next step and evidence reference are copied; a
  completion also records `verified: {revision, contract, at}`, the source revision and
  engineering contract digest it was accepted against. Only such a completion readies
  dependent tasks. A session whose task was taken over can no longer step it.
- `failed`, `abandoned` and a return to `pending` are set explicitly with `plan-update`,
  which also adds tasks, dependencies and decisions. It is refused when the plan changed
  since `--expected-revision`, when dependencies are unknown or cyclic, and for a task held
  in another session unless `--take-over` is given. A plan is `completed` only when every
  task is completed or abandoned.
- Craft closes a plan itself in the write that finishes its work: the `task-step`,
  `plan-integrate` or `plan-update` that leaves every task completed (and integrated, for a
  worktree task) or abandoned, with at least one completed, sets the plan `completed` and
  says so in its output with what is left: report the outcome; closing the ticket or opening
  a pull request stays the user's call. A plan with a ready, held, blocked, failed, escalated
  or unintegrated task stays open, as does one with nothing completed. A `plan-update` that
  adds a task or sets one back to `pending` reopens a completed plan, for example when a
  review adds work; `"status": "open"` reopens it explicitly, and a plan reopened without
  work left is closed again at the next session start. An abandoned plan stays abandoned.
- When a session starts, it first closes open plans whose work is done, then lists up to
  three open plans, newest first, with ready tasks and held tasks (`here` when this session
  holds one, and minutes since its last step). To continue a task held in another session, repeat `task-start` with `--take-over`:
  continue the same work only after verifying that its owner stopped or handed it off,
  or when the user explicitly requests reassignment. A similar task or stale timestamp
  alone is insufficient. Taking over the record does not stop earlier tools or writers;
  coordinate overlapping work before editing. Its task record and checkpoint are copied
  into this session; the earlier session's records are not changed and no authorization
  is renewed.
- References are opaque labels; reading a tracker issue is a separate, authorized
  [service operation](COMMANDS.md#services). `plan --reference tracker:PROJ-123` finds the
  plans that link it.

#### Coordination

```bash
craft plan-next    --root <project> --plan checkout-retry --session <host-id>
craft task-start   --root <project> --session <host-id> --plan checkout-retry --ready
craft plan-release --root <project> --plan checkout-retry --task b --session <host-id> --reason "Needs a decision"
```

- `plan-next` only reads. It names the `next` task and groups the rest in plan order:
  `ready` (children of a parent this session holds first; a task whose paths a running task
  owns waits instead), `held` here, held `elsewhere`
  (with `idleMinutes`, `stale` after 120 minutes without a step, `orphaned` when the holding
  session's folder is gone, `worker` when this session assigned it), `waiting` with the
  unfinished tasks they wait on, or the running tasks owning their paths (`stuck` behind a failed or abandoned one, which only
  `plan-update` resolves), `retry` (failed with attempts left), `exhausted`, `parents` whose
  children are all done, `integrate` and `needsUser` (see parallel workers); `workers` counts
  this session's running workers.
- `task-start --plan P --ready` claims that next task. The claim under the plans lock
  decides, so two sessions asking at once get different tasks. It never takes over a task
  held elsewhere, stale or not; nothing is released by age.
- Every start of a task counts an attempt; continuing it with `--take-over` does not. A task
  allows three starts unless it sets `maxAttempts` (1..10); then the claim is refused until
  `plan-update` raises `maxAttempts` or abandons the task.
- `plan-release` returns a held task to `pending` for any session to claim and removes this
  session's binding to it; `--reason` becomes its next step. Another session's task needs
  `--take-over`; a parent is released after its held children.
- A take-over of an orphaned task carries nothing (`carried: false`); the task continues
  from the plan.

#### Child tasks

A plan task may name a `parent` (one level deep), the paths it owns, an engineering contract
and the shape of the result it returns:

```json
{"id": "api", "goal": "Add the API", "parent": "split", "dependsOn": ["model"],
 "acceptance": ["API exported"], "scope": {"paths": ["src/api/**"], "worktree": "wt/api"},
 "contract": "contracts/api.json", "returns": "The exported API"}
```

- A parent completes only after every child is completed or abandoned; a child cannot wait
  for its own parent. The session holding the parent can start a child and return to the
  parent with `task-start --plan P --task <id>`; the parent stays `running` meanwhile.
- `scope.paths` are project-relative patterns: `*` within a name, `**` across folders, and a
  pattern naming a folder covers everything below it. When the task starts, its claim
  records the source revision and the files already changed. `task-step --complete` is then
  refused with `scope exceeded` when a file committed or changed since the claim lies
  outside the task's paths (a parent also accepts its children's); widen them with
  `plan-update`. When the changed files cannot be told completely (no Git, more than 64
  files already changed at the claim), the step reports `scope: {checked: false, reason}`.
- While the task runs, the prompt hook names in one line the files changed since its claim
  outside the files it declares (its `scope.paths` and `files`, with its children's): new
  untracked files count, an edit already there at the claim and left alone does not. The line
  comes again only when that set changes; `craft session` shows it as `planDrift`. A task that
  declares only `files` records the claim's source too. No line is given for a task that
  declares no files, works in its own worktrees, or whose changes cannot be told completely.
- `contract` is loaded as the engineering contract of `task-start --plan` unless
  `--contract` is given; [acceptance contracts](ACCEPTANCE.md) then gate completion.
- `returns` describes the expected result; the result given at completion is what dependent
  tasks see.
- `scope.worktree` is declared for the task and shown to it; it is not created or enforced
  (worker worktrees come from `plan-assign`, below).
- `plan` and `plan.md` list unfinished tasks that may work at the same time on intersecting
  paths under `overlaps`. Starting a task, by `task-start --plan` or `plan-assign`, is
  refused while a running task that may work at the same time owns intersecting paths.

`task-start --plan` returns the task's envelope, also shown by `craft plan-envelope --plan P
--task T`: the task, its dependencies with their results and latest evidence, its parent
with a reference to the holder's last checkpoint (session, revision, time, next step), its
children, the latest eight decisions and the plan's references, at most 16 KiB. It carries
no conversation, other tasks' work or secrets. `--brief` emits it as a worker `brief`
([host control](HOST-CONTROL.md)): sources are the references and dependency results,
restrictions the owned paths.

#### Parallel workers

A session may delegate ready tasks that own paths to workers, which the host's agent tool
runs; `craft` claims, isolates and integrates, and starts nothing itself:

```sh
craft plan-assign    --root <project> --plan checkout-retry --task api --session <host-id> [--shared]
craft task-start     --root <project> --session '<host-id>/checkout-retry/api' --plan checkout-retry --task api   # the worker
craft plan-integrate --root <project> --plan checkout-retry --task api --session <host-id> [--escalate --reason "..." | --discard]
```

- `plan-assign` claims the task for the worker session `<session>/<plan>/<task>`; the
  assigning session keeps its own binding. It is refused for a task without `scope.paths`,
  at `efficiency.delegation.maxWorkers` running workers of this session (default 3, 0
  disables), and, like any start, while a running task that may work at the same time owns
  intersecting paths. It returns the envelope, the worker `brief` and the worker's start command.
- Isolation: for each repository of the task (its `repositories`, else the root when it is a
  repository's top folder) a worktree is made at
  `.craft/worktrees/<plan>/<task>-<attempt>[/<repo>]` on the new branch
  `craft/<plan>/<task>-<attempt>` from the current `HEAD`, where `<attempt>` is the attempt
  the assignment starts. Add `.craft/worktrees/` to
  `.gitignore`; `plan-assign` refuses until Git ignores it, and refuses when the task's paths
  hold uncommitted changes that the worktree would miss. An existing branch or folder is
  refused, never reused. A plain folder, or `--shared`, has no worktree: the worker changes
  only its owned paths in the shared checkout, which the overlap rule protects.
- The worker's `task-start` binds its worktrees as repositories, and the scope check of
  `task-step --complete` runs there. A completion is checked against what the worktrees hold
  before anything is committed; a refused one leaves them as they were. An accepted one
  commits that on their branches (consumer commit hooks apply) and records each branch head.
- A completed worktree task readies dependents, and lets its parent and the plan complete,
  only once integrated; `plan-next` lists it under `integrate`. `plan-integrate` (by the
  assigning session) refuses a branch that moved since verification, a checkout in the middle
  of a merge or rebase, and uncommitted changes in files the branch changes. It tries the
  merge without touching the checkout (Git 2.38+); when clean, it merges each repository
  with one `--no-ff` merge commit, removes the worktrees and deletes the merged branches.
  Nothing is pushed.
- On conflicts nothing is merged: the task returns to `running` in the integrating session,
  counting one attempt, with the conflicted paths and the coordinator commit to merge. That
  session continues it with `task-start --plan P --task T` (bound to the worktrees), merges
  the commit in the worktree, resolves, verifies and completes it again, then runs
  `plan-integrate` again. When no attempt is left, or after `--escalate --reason`, the task
  `needsUser`: `plan-next` and the session-start line show it until it is integrated or
  discarded.
- `--discard` drops the result: the task is `pending` again and its worktrees are removed
  when clean; the unmerged branch is kept and reported, and a later assignment gets its own. `plan-release` by the assigning
  session, or `plan-update` setting a worktree task back, removes its worktrees the same way.
- A worker assignment recorded through the [host control](HOST-CONTROL.md) with scope
  `plan:<plan>:<task>` that ends `failed`, `cancelled` or `not-started` releases its task.

Plans live in `.craft/state/plans/<plan-id>/` of the repository's main checkout, which its
linked worktrees share: a plan created in one worktree is read and claimed from the others
and survives the worktree's removal. Craft finds the main checkout from Git's own files
without starting Git; a main checkout, a bare repository's worktree, a submodule, a folder
outside Git, or a link that does not lead back keeps its own plans. Sessions and other
records stay with each worktree. `plan.json` is the record; `plan.md` beside
it is regenerated after every change for people to read and is never read back.
`plans/index.json` is a rebuildable summary. A plan-bound task binding is version 2; older
`craft` versions refuse it, so stop them before upgrading, as for other state changes. A
plan is written at the first version holding the fields its tasks use: version 4 once a
task is assigned to a worker (`owner.parent`, `work`, `integration`); version 3 once a
task records `attempts` (its first claim), `maxAttempts` or `verified`; version 2 when tasks
use `parent`, `scope`, `contract` or `returns`; otherwise version 1. Older versions refuse
newer plans.

Opt-in acceptance contracts (`--contract`, `--acceptance-evidence`) are described in
[acceptance contracts](ACCEPTANCE.md).

#### Planning evidence

A plan document is not a work plan. A file written while the session's request established
the `plan` intent ([routing](ROUTING.md#hints-and-guidance-size)), such as a requested
`PLAN.md`, is recorded as the session's planning evidence: its path, content hash, a
revision that rises with each new content, and `intent: "plan"`. An edit tool records it when
the edit finishes. Whatever tool wrote it, a shell redirect included, the turn end records
each file Git reports added, modified or untracked whose modification time is not before the
request that established `plan` (the intent record's `since`, Unix milliseconds). A file
changed earlier is not evidence. Git reports paths from the repository root, so a project
below it gets evidence from edit tools only. The text is never parsed:
it creates no tasks and does not mean execution has started. Turning it into a work plan
stays an explicit `plan-create`. Checkpoint recovery and `craft session` list the session's
evidence with whether each file still has the recorded content. A new session without a
task is offered the evidence of earlier sessions whose files are unchanged.

### Several repositories

From a folder that contains several repositories, select the task's repositories
explicitly (up to eight); siblings are never scanned:

```sh
craft task-start --root <workspace> --session <host-id> --task update-contract \
  --goal "Update producer and consumer" --repository producer --repository consumer
```

Each repository keeps its own revision and fingerprints; a change in any selected one
invalidates evidence. Each repository's own instructions and rules still apply. Missing
repositories are reported as unavailable, never silently dropped.

### Private scratch

`workspace-open` gives the task a private scratch directory, created only when asked for:

```sh
craft workspace-write   --root <workspace> --session <host-id> --operation investigation --data artifact.json   # {"name","content"}
craft workspace-promote --root <workspace> --session <host-id> --operation investigation --data promotion.json  # {"name","purpose"}
craft workspace-release --root <workspace> --session <host-id> --operation investigation
```

Managed writes are bounded and never overwrite. Promotion keeps a named file as evidence with
its source fingerprint; never promote credentials, transcripts or prompts. An operation's
owner is its session/task/operation identity. Completing the task removes scratch once no
worker scope is still open; `workspace-clean` reclaims closed and stale workspaces. At
capacity, the oldest inactive workspace is evicted first, then the oldest open one of another
task. `craft settings` shows the limits (`workspace.*`).

## Recommendations for review, delegation and compaction

```sh
craft task-offer        --session <id> --root <project> --action review --scope review:current-source --benefit "Check the risky change" --evidence checks/current --data facts.json
craft task-decision     --session <id> --root <project> --offer <id> --decision approved --evidence user-message:12
craft task-action-check --session <id> --root <project> --offer <id> --data facts.json
```

An offer states trigger, benefit and scope. Ask the user through the host's question
mechanism and record `approved` or `declined` only from a real answer; silence is never
approval. `facts.json` holds caller-verified observations (for example
`{"allowed":true,"supported":true}`), not grants. Source, policy, scope or risk changes
require a new evaluation.

- **Review** is offered for declared risks (`task-start --risk security`) on verified source.
- **Compaction** needs a safe boundary, fresh occupancy, a fresh continuation and reliable
  host compaction.
- **Workers** need a configured role/model mapping, more than one independent task and a
  fresh `workers` observation (capacity, occupied slots, session, time; valid for 30
  seconds). All workers of a task tree share one ceiling.

`ready: true` means the declared decision and prerequisites passed revalidation, not that
anything ran. Execution belongs to the host or to an integration driving the
[host controls](HOST-CONTROL.md).

## Session summary

When a turn ends, the user reads one line on what Craft did in the session so far:

```text
Craft this session: 4 standards findings raised, 2 fixed, 1 left in place after an edit · 2 weakened tests flagged, 1 fixed · 1 test run that ran no test caught · 1 passing verification refused after a failing test run · 3 lookups answered from the project index · 1 context restored after compaction
```

Hook runs that gave no answer are named too: `1 hook failure` when the runtime could not
decide (most often a project file it cannot read), counted once per event by the delivery
hook. A hook whose input was too large or unreadable cannot tell which session sent it, so
`craft doctor` counts those (see [Checking an installation](INSTALL.md#checking-an-installation)).

Only what happened is named, and a session in which none of it happened shows no line. The
line appears again only after it changed, and never beside a stop the review holds. It is the
host's own message to the user (`systemMessage`), not context for the model, on Claude Code,
Codex and Gemini CLI; Cursor and Copilot have no such message at the end of a turn, so there
the line is in `craft session` only. Codex shows it in its interactive interface; `codex exec`
prints no hook message, so a non-interactive run reads the line from `craft session` too. `routing.sessionSummary: false` shows none.

A standards finding counts as raised once, when a check first finds it, and as fixed when a
later check of its file or commit no longer finds it. One still open at the end of a turn is
either *left in place after an edit*, when the model was told it and a later edit of the same
file kept it, or *left open*, when no edit touched it since. A check the turn-end review runs is
not an edit, so it never makes a finding left in place. `craft session --json` gives these as
`findingsRaised`, `findingsFixed`, `findingsDismissed` and `findingsLeftOpen`.

The same message names one next step when Craft holds a fact that calls for it, and only then:

```text
Craft next: craft check --stage commit (1 declared check covers files changed since it last ran)
Craft next: context 81 %: compact or start a new session; the session's checkpoint is on this commit
```

A declared check of the commit stage (or the step stage) that covers a file the turn changed
comes first, until a `craft check` run of the session at that stage or later follows the
change. Then the task bound to the session (`task-start`): while it is open, the first required
acceptance criterion that no evidence record names (`acceptance "value" of task fix has no
evidence yet`; whether recorded evidence is current is for `craft session` to say); once a task
of a Craft work plan is completed, the plan's next ready task with the command that starts it
(`plan task second (Document the API) is ready: craft task-start --plan api --ready`). Nothing
is claimed or started for you. Otherwise, a context observation of the session at or past
`efficiency.context.compactAt` names compaction when a saved continuation is on the commit the
project is on, and asks for a checkpoint first when there is none or it is on another commit.
Occupancy is never estimated: without a fresh observation, from the Claude Code status line or
Codex, nothing is said about context. A next step is said once while it applies, after the
summary when both are new. `efficiency.advice.nextStep: false` or `efficiency.advice.enabled:
false` turns it off; `routing.projectChecks: false` leaves checks out of it.

| Count | Counted when |
|---|---|
| Standards findings raised | A check of a written file, a commit message or the stop review reports a finding the session was not yet told for that file |
| Fixed | The same kind of check runs on that file again and no longer finds it |
| Weakened tests flagged | The turn-end review found a test change that weakens what the suite checks, or an existing assertion with a rewritten expected value (see [stop review](ROUTING.md#stop-review)); said apart from standards findings, and fixed when a later review of the file no longer finds it |
| Test runs that ran no test | The model was told a test command executed no test |
| Passing verifications refused | `task-step` refused to record a passed verification because the test run that decides the current tree failed or ran no test |
| Lookups answered | A prompt or search got its answer from Project Intelligence in the hook |
| Contexts restored after compaction | A task or checkpoint was restated after the host compacted the context. What a session start restates is not counted: a session the host starts again keeps its transcript |

`craft session --session <id>` prints the same line, the bytes of context the session's hooks
returned, the pieces left out to stay under a host's hook output ceiling and the lookup
answers held back as repeats or over the session budget ([routing](ROUTING.md)); `--json` has
them under `delivered`. The counts come from the session's `delivered.json`, which holds
counts and short hashes, never delivered text, and needs `routing.sessionRecords`.

With managed lookup on, a `Searches:` line counts the searches the model ran that a hook
lookup could answer (a search tool's pattern, or an `rg`, `grep`, `git grep` or
`Select-String` in a shell command, also behind a wrapper or in a shell's script), each once
per tool call: how many were answered, and every other one under the one
reason it got no answer (`delivered.searches` in `--json`):

| Reason | The search got no answer because |
|---|---|
| `not-code` | it reads another command's output, not the project |
| `not-identifier` | its pattern is not one literal code name |
| `unsupported-form` | Craft does not read its form: a wrapper that may run another program, such as `npx`, `xargs` or `env -i`, a program path, several searches or patterns, an inverted match, a pattern file or a pattern the shell builds at run time |
| `other-checkout` | it reads another checkout or outside the project: a sibling worktree, a worktree or repository nested below the root, or a folder Craft cannot place, such as after `cd` with no folder or a path with `~` or `$`. A search tool's path, a `cd` or `git -C` before the search and the files or folders it names decide where it reads |
| `index-not-ready` | the index is still being built; the model was told so once |
| `over-time` | the lookup's index refresh ran out of its time first |
| `withheld` | the answer was incomplete; `withheld` counts why, as [Project Intelligence](PROJECT-EVIDENCE.md) lists |
| `repeated` | the same answer is already in this context window |
| `answer-budget` | the window's answer budget is spent |
| `context-taken` | other context the hook gave at that tool call took its place |
| `failed` | the lookup or the hook failed with an error |

The searches seen are the answered ones plus every skip. Claude, Codex and Copilot name each
tool call, so an event a host sends twice counts once; on other hosts each event counts. Tool
calls that search no file's contents are not counted: a `pattern` counts only from a tool named
for a content search (`grep` or `search` in its name), not from `Glob` or another tool's argument. The record
keeps the counts and hashes of recent call ids, never a pattern, path or command, and nothing
of it reaches the model. A hook the host stops at its own timeout records nothing, so its search
is not counted; `over-time` is the lookup's own time limit within the hook.

After a `craft check --session <id>`, `craft session` also shows that run in a `Checks:`
line: its result and stage, how many checks ran, passed, were skipped and were left to a
later stage, and whether the tree is still the one the checks ran on (`lastCheck` in
`--json`; `current` is `null` when the tree cannot be fingerprinted).

## Across sessions

Each turn end also writes the session's counts into the repository's value ledger, on every
host, whether or not the host shows the line and whatever `routing.sessionSummary` says. It
reads the session's `delivered.json`, so it needs `routing.sessionRecords` as the line does.
`craft report` sums them over a period, the last 7 days unless `--since 30d` or
`--since 2026-12-01` says otherwise:

```text
Craft in this project since 2026-12-01: 5 sessions (2026-12-02 to 2026-12-08)

Findings: 12 raised, 8 fixed, 1 left in place after an edit, 3 left open
  standards: 7 raised, 5 fixed, 2 left open
  declared rules: 4 raised, 3 fixed, 1 left in place after an edit
  commit messages: 1 raised, 0 fixed, 1 left open
  weakened tests: 2 raised, 1 fixed, 1 left open

By rule:
  commits/conventional-commits: 1 raised, 0 fixed, 1 left open
  …

Test runs that ran no test: 2
Passing verifications refused after a failing test run: 1
Completions reported while required steps were unmet: 1
Reported results contradicted by what Craft observed: 0
Required steps whose evidence was on an earlier revision: 2
Lookups answered from the project index: 31
Contexts restored after compaction: 1
Commands refused by the safety policy: 0
Hook failures: 0
```

The kinds are standards (anchor checks), declared rules (`standards[].match`), module
boundaries, commit messages, design-debt markers and weakened tests; a rule is named
`<standard>/<rule>`, and a weakened test by its rule alone (`skipped-test`).
The three counts after the test runs come from the [change record](ACCEPTANCE.md#change-record):
a task `task-step` first reported complete while steps were unmet, and the contradicted and
stale steps among those a turn's end said, listed or not. `--json` gives the same sums with every count present.

Every number is something a hook observed in a session; nothing is estimated, sampled or
inferred, and no model decides any of it. Limits:

- A session's counts reach the ledger at a turn end. What happened after the last turn end of
  a session (a host that stopped, a crash) is not in the ledger.
- A session record remembers open findings in its 64 most recently checked files, 32 each, and
  names 64 rules; findings past those count in the totals and their kind only. A ledger entry
  names the 32 rules with the most findings.
- The ledger keeps sessions written in the last 90 days, at most 256 of them and 1 MiB. It
  holds counts and rule names only: no path, file content, prompt or session id (a session is
  a one-way identity). It lives in the private state directory beside the repository's plans
  and is shared by its worktrees; it is never exported.
- A finding is identified by its standard, rule and message, so one fixed and introduced again
  with the same message is raised again.
- A count or a kind of finding written by a later Craft version is kept in the session record
  and the ledger and left out of the report.
- Versions up to 0.0.11 have no ledger and no `craft report`, and cannot read a session record
  that holds counts they do not know. After a rollback to one, the ledger stays as it was and
  the sessions it runs go uncounted. Once a later version is back, the earlier counts are there
  once, and the report says how many sessions ran on such a version, and which:
  `Not counted: 2 sessions ran hooks of Craft 0.0.11, …; what they caught is unknown, not zero`
  (`activity.uncounted` in `--json`). It reads that from the retained telemetry events, so with
  telemetry off, or once those events were rotated out, such sessions are not named.

## What is measured

| Measure | Source | Limits |
|---|---|---|
| Pack context | `context-report`: selected files, hashes, bytes, estimated tokens | Selection is not proof of loading; estimates are not occupancy |
| Context occupancy | A fresh, session-bound host observation (`usage.kind: "current-context"`) | Cumulative or billing tokens never count; otherwise unknown |
| Pack activity | Receipts of pack commands for the session | Not host tools or provider usage |

Commands that measure installed guidance (`context-report`, `task-step`, `session`,
`task-offer`, `task-action-check`) find the packages the host installed beside the running
runtime; `--bundle` names other package roots. `task-features` and `task-feature` show and
declare feature outcomes for evaluations; declarations are marked as such.

## Context pressure and continuation

Occupancy bands default to elevated at 60%, high at 75% and saturated at 85% (`policy.*`).
Useful work continues; a high-pressure step is finished before context is reconsidered. At a
safe boundary a stable task with reliable compaction gets "checkpoint, then compact"; a
saturated session with stale assumptions gets "checkpoint, then new session". Unknown
occupancy produces no pressure advice. Session age alone never triggers a reset.

"Reliable compaction" means the host has a manual compact command and the continuation is
checkpointed; it is not a control Craft can trigger.

Context limits are listed per exact host model name: the bundled host table, overridden
field by field by `execution.hosts.<host>.contextLimits` in the project. A listed
`windowTokens` is used only when the host reports no window; the usage then says
`capacitySource: "model-context-limit"`. At high pressure, listed models with a larger
window appear as `largerWindowModels`. No working budget is assumed. A project that sets
`budgetTokens` for a model gets a separate cost reminder: past the budget, every turn
resends the whole context, so at a safe boundary the advice is to resume from the fresh
checkpoint in a new session (or save one first). Window pressure keeps its own advice.

```json
{ "execution": { "hosts": { "claude": { "contextLimits": {
  "claude-opus-5-5": { "budgetTokens": 200000 }
} } } } }
```

Before any context recommendation, the saved continuation must match the task and the current
repository fingerprints. A continuation has ten required fields (`goal`, `currentState`,
`completed`, `approach`, `evidence`, `filesChanged`, `validation`, `remainingWork`,
`blockers`, `nextStep`):

```sh
craft checkpoint-save --root <project> --session <id> --task <task-id> --data handoff.json
craft checkpoint-read --root <project> --session <id>
```

A new session adopts the task ([handoff](#session-identity-and-handoff)), then reads the
checkpoint, the current diff and routed guidance; it does not replay the conversation and never
renews authorization.

## Checkpoint and recovery

A checkpoint stores explicit metadata (task, authorization reference, next step, sources,
continuation) with Git HEAD, status and working-tree fingerprints. Recovery compares them
with the current tree. Check `changeDetection.complete`: `changed: null` means "unchanged"
could not be established, and evidence for a changed revision must be rechecked.

Automatic snapshots at turn end and context transitions are on by default
(`checkpoint.enabled`). Some hosts fire compaction hooks asynchronously, so save the
continuation at milestones rather than relying on a final callback.

When a session with a bound task restarts or its context is restored, the hook gives the model
a resume of the task instead of checkpoint data; fingerprints and hashes stay available
through `checkpoint-read`. It opens with "Craft task records to resume from (saved by this or
an earlier session; no authorization implied, recheck evidence when source changed)" and holds:

- `task`, `goal`, `stage`, `status`, `done` (completed results), `files` and `next`;
- `state`, or `open` with the last result when the task is failed or blocked;
- `source`: unchanged since the last checkpoint, changed (recheck evidence for changed files),
  unknown (recheck before relying on it), or steps accepted against other source;
- `decisions`: the latest eight current ones, one line each (`d2 (user): what — because why;
  rejected: alternative`); `earlierDecisions` counts hidden ones;
- `steps`: the latest eight receipts as "stage target outcome (evidence)".

It stays within 4096 bytes; steps, then the oldest decisions, give way first. A session
without a bound task keeps the session line and checkpoint recovery as before.

The resume is prepared when the host says it is about to compact, and delivered once, at the
first event after it that can show context:

| Host | After compaction |
|---|---|
| Claude Code, Codex | SessionStart `compact` |
| OpenCode | `session.compaction.ended` |
| Copilot CLI, Gemini CLI | Next prompt |
| Cursor | Next tool result (prompts cannot carry context) |
| Antigravity | None: it reports no compaction to hooks; a new session adopts the task and gets the resume from `task-adopt` |

A resume the host's hook output ceiling leaves out stays pending for the next such event.
`craft session --session <id>` says what became of the last one, in a `Resume after
compaction:` line (`resume` in `--json`): delivered, with the host event and time; prepared and
not delivered yet, with the events it waits for and how often the ceiling left it out; nothing
to restate (no bound task, kept rule, scope standard or session decision); or, on a host that reports no
compaction, that none can be prepared. `craft doctor` gives the same per host over the
sessions its telemetry recorded ([checking an installation](INSTALL.md#checking-an-installation)).

## State storage

```text
.craft/
  project.json
  telemetry.json
  state/
    sessions/<session-id>/
      manifest.json         # created, workspace identity, host when a hook created it
      checkpoint.json
      task.json             # active task binding
      activity-<id>.json    # per-task activity, lookups, attempts and decisions
      decisions.json        # decisions while no task is bound, and the implicit task
      restore.json          # last compaction's resume: prepared, delivered by which event
      next-call.json        # context a tool hook found, held for the next model call (Antigravity)
      workers-<id>.json  control-<id>.json  routing-<id>.json(.generation)
      intent.json           # intent the requests established, routed files, planning evidence
      delivered.json        # what hooks delivered: bytes, answers, findings, the summary line
      test-runs.json  check-runs.json   # observed test runs and craft check runs, with their tree
      reviews.json          # reviews checked with review-check --session: revisions, verdict
      carried-sources.json  # contents a whole-tree commit of the session carried forward
    telemetry/              # events.jsonl(.1), summaries.json, key.json, captures.json, settings.json
    intelligence/           # project.sqlite(.lock), project.sqlite.backup
    workspaces/             # guard.json, <workspace-id>/{owner.json,scratch/,evidence/}
    notices/                # conventions.json: the proposals a session start last named
                            # practice.json: recent commit subjects of the commit checked out
    ledger.json             # what each session counted, for craft report (main checkout's)
```

Session IDs are hashes of the host session; raw names never become paths. Each root, whether
a Git worktree, a folder of repositories or a plain folder, has its own `.craft/state/`;
linked worktrees have their own. Craft puts a `.gitignore` into `.craft/state/`, so Git does not
list it; an existing one stays. Add `.craft/worktrees/` to yours when you use parallel workers;
Craft never edits the project's ignore rules, and changes Git metadata only
through `plan-assign` and `plan-integrate` (worker worktrees, their branches and merge
commits). Lookup, snapshots, review and exports exclude state regardless
of ignores. `craft settings` shows the directory.

State of earlier plugin versions is neither read nor cleaned: `.craft/state/<worktree-id>/`,
files directly in `.craft/state/`, `.git/craft-state/` and `.capabilities/state/`. Stop older
installed plugins and delete those folders by hand; their sessions start fresh.

```sh
craft state-clean --root <project>            # preview
craft state-clean --root <project> --apply    # remove what the preview lists
```

Session directories are kept until cleaned explicitly. `state-clean` lists each one with its size and idle days, and removes it with `--apply` only when no record in it
changed for 14 days, it holds only records Craft writes, no lock or lease is held and no open
workspace may belong to it; its checkpoint goes with it. Anything else is kept with a reason.
A directory is set aside, listed again and removed only if unchanged; an interrupted cleanup
finishes on the next run.

Shared families are only measured: `shared` lists each one's bytes and files, or why it
could not be measured, and what keeps it bounded. Telemetry rotates, workspaces follow
`workspace-clean` and the evidence database is rebuilt on request (`project-evidence
rebuild`, then `refresh`).

## Lookup reuse

`locate` scans all fresh literal terms in one bounded pass. With a session and task it also
reuses earlier results while the revision, scoped files, manifests and configuration are
unchanged; any change rescans the affected scope. `--data` accepts staged requests where
dependent terms are returned as deferred instead of run. No match is not proof of absence.

## Attempts and capability classes

```sh
craft session-attempt --root <project> --session <id> --task <task-id> --data attempt.json
```

Record acceptance attempts, not every tool call: `operation`, `target`, `approach`,
`evidence`, `outcome`, optionally `profile` and `escalationReason`. The same failure on
unchanged source counts against a budget (default three). The first no-progress failure
suggests a different approach; at the limit, return control or escalate along a configured
chain. Permission and tool failures stop as blocked; a stronger model never retries them.
A `quality-failure` recorded while Craft saw the current tree's tests fail stays open until a
`passed` attempt recorded once it saw them succeed; a pass that is only reported leaves it open.

| Class | Typical work |
|---|---|
| economical | Lookup, extraction, formatting, deterministic checks; prefer a tool first |
| standard | Routine implementation, focused debugging, tests, bounded review |
| strong | Architecture, ambiguous debugging, distributed consistency, security-sensitive work |

Classes are recommendations, not price rankings. Exact model names live in the consumer's
`execution` configuration; see [model advice](ROUTING.md#delegation-and-model-advice).

## Host support

| Host | Automatic occupancy | Native controls offered as advice |
|---|---|---|
| Claude Code | Status-line payload (current input and cache counts) | `/compact`, `/clear` |
| Codex | None mapped | `/statusline`, `/compact`, `/new` |
| Copilot | None mapped | `/context`, `/compact` |
| Gemini CLI and extension | None | `/compress` |
| Others | None | None mapped |

Each host entry in `hosts/session.json` (and each export's `sessionAdvice`) also declares
what the host itself offers, separately from what Craft reads:

| Field | Values | Meaning |
|---|---|---|
| `usage` | `statusline`, `transition-snapshot`, `native-ui`, `none` | Where the host exposes occupancy. Only `statusline` (Claude) is ingested; a `transition-snapshot` arrives when compaction already started |
| `nativeAutoCompact` | `documented`, `unknown` | Whether the host documents its own automatic compaction. Craft never configures it |
| `control` | `none` | A connected transport Craft could use to request compaction. No export ships one |
| `completion` | `none` | A durable receipt that a compaction finished. Without it there is no verified context cycle |

A manual compact command is `commands.compact`; it is what "reliable compaction" requires.

## Host observations

`host-setup --host <host> --package <package>` previews display configuration, compaction
controls, editable configuration keys and opt-in permission suggestions for the installed
launcher. `--apply` configures only the Claude Code display on macOS/Linux, preserving
other settings and refusing to replace an existing custom display. Setup never grants
permissions or changes native auto-compaction. Exported `sessionAdvice.setup` names this
entry point. See [installation](INSTALL.md#first-use).

A Claude status-line callback now retains its latest valid observation in the native
payload's worktree. A later `session --session <actual-id>` reuses that snapshot; use the
same project root and session identity. Explicit usage declarations take precedence.
Missing, stale, invalid and cross-session usage remains unknown.

A connected integration can also forward a bounded native event:

```sh
"<package-root>/support/craft" host-observe --host codex --session <thread-id> \
  --root <project-root> --data native-event.json --observed-at <receive-time>
```

The owning transport supplies an ISO receive timestamp, not a new timestamp invented when
replaying a saved file. Intake rejects events more than two minutes old, future timestamps,
wrong session identities and updates older than the retained snapshot. `session` applies its
ordinary configurable observation freshness window as well. No private host transcript is
read. This command is an integration boundary, not an app-server connection or authentication
of caller-supplied data.

The Codex adapter accepts `thread/tokenUsage/updated` and the `item/started` / `item/completed`
notifications for a `contextCompaction` item. Latest request `last.inputTokens` supplies
input occupancy, including cached input once; `total` supplies cumulative session
consumption separately under `hostContext.consumption`. Latest-request input does not count
messages/tools appended afterward or the output reservation. Missing model capacity leaves
pressure unknown. A plugin alone cannot subscribe to its host's app-server connection.

Mapped before/after-compaction hooks retain lifecycle observations on their own. Starting
or resuming compaction invalidates the saved occupancy; a fresh usage event is needed to
restore it. Codex completion requires matching item and turn identities to the start;
unpaired completion stays `completion-observed`. An after-compaction hook stays
`resume-observed`; `hookCompaction` preserves that phase separately when a more precise
native item is already known. Hook phases never replace a native item identity. Neither status establishes that task continuation was verified: compare
the checkpoint and current source independently. `hostContext` is the latest timestamped
snapshot, not an event history, a compaction request transport or billing evidence. It is
bounded to one 16 KiB record per session and participates in normal `state-clean` retention.

Native protocol sources: [Claude status-line payload](https://code.claude.com/docs/en/statusline)
and [Codex app-server events](https://learn.chatgpt.com/docs/app-server). Native automatic
compaction belongs to the host; `nativeAutoCompact` declares documentation support rather
than the setting or runtime state of a particular session.

## Settings

`craft settings --root <project>` shows the effective policy, where each value came from
and the private state directory; every `routing` switch over what a hook shows or records is
listed, with its bundled default where the project sets none. `features` adds the switches read outside that merge, each
with its origin: Project Intelligence (`evidence.enabled` in `.craft/project.json`), the
background index warm-up (`CRAFT_EVIDENCE_WARM=0` in the host environment; not started on
Windows) and telemetry (`.craft/telemetry.json`). Precedence: bundled defaults, the
organization file, the user file (`~/.config/craft/preferences.json` or `--preferences`),
project `.craft/project.json`, task overrides (`--data`); see
[configuration layers](#configuration-layers). Task overrides accept only `routing`,
`checkpoint`, `workspace` and `efficiency`. No layer grants permissions.

A fully manual policy:

```json
{
  "routing": {
    "promptHints": false, "editHints": false, "dedupeHints": false, "standardChecks": false,
    "stopReview": false, "testRuns": false, "workerStandards": false, "sessionRecords": false,
    "sessionSummary": false, "conventionProposals": false, "projectChecks": false
  },
  "checkpoint": { "enabled": false },
  "efficiency": {
    "lookup": { "enabled": false, "reuse": false },
    "batching": { "enabled": false },
    "attempts": { "enabled": false },
    "advice": { "enabled": false, "nextStep": false },
    "review": { "mode": "manual" },
    "context": { "action": "manual" },
    "delegation": { "mode": "manual", "maxWorkers": 0 }
  }
}
```

With this policy and `evidence.enabled: false` in `.craft/project.json`, hooks show the model
nothing: no hints, answers, standard checks, stop review, test notices, subagent standards,
resume or session identity line (the line follows `checkpoint.enabled`, as the task commands
that take it do), and keep no session records under `.craft/state`: `sessionRecords: false`
stops the established intent, its routed files, planning evidence, the pending-resume mark and
the delivery record with its summary line, and `testRuns: false` the test-run history. Features that read those records then see no
established work, a declared verification pass is not checked against an observed run, and a
contract's `check` criteria can take evidence only from `craft check --session`.
What stays on, and why:

| Stays on | Why |
|---|---|
| Local telemetry | Off with `{"local": false}` in `.craft/telemetry.json` |
| A compaction in a host context the status line or `craft host-observe` keeps | Retires the occupancy measured before the compaction; without that record a compaction writes nothing |
| Skill listing and package instructions the host loads | Read by the host from the installed plugin; disable the plugin in the host to remove them |

Explicit commands keep working under any policy.

## Configuration layers

An organization and a user can each declare a baseline once; every project on the machine
inherits it and overrides only what differs. A team can share a baseline across projects
through a repository or folder each project adopts at a pinned revision
([team baseline](#a-team-baseline-shared-by-projects)).

| Layer | File | Notes |
|---|---|---|
| Organization | The path in `CRAFT_ORGANIZATION_CONFIG`, else `/etc/craft/organization.json` (Linux), `/Library/Application Support/Craft/organization.json` (macOS). Windows has no default location: set the variable | A file an administrator or a host's managed settings distribute; Craft contacts no server. An empty variable means no organization layer |
| Team | `.craft/baseline/layer.json`, pinned in `.craft/project.json` | Adopted with `craft baseline`; used only while its content matches the pinned digest |
| User | `~/.config/craft/preferences.json` | The same file that held personal switches before |
| Project | `.craft/project.json` | Everything in [project configuration](PROJECT-CONFIG.md) |

A baseline file takes the fields that make sense across repositories: `routing`, `checkpoint`,
`workspace`, `efficiency`, `standards` (by `anchor`, `checklist` or `run`, scoped by language,
layer, intent or path), `anchors.defaults` and `anchors.disables`, `skills.disables`, `safety`,
`execution` and `review`. What names one repository's files or modules stays in the project;
a baseline file that sets it is refused. `formatVersion` is optional there.

```json
{
  "formatVersion": 1,
  "standards": [
    { "id": "commits", "anchor": "conventional-commits" },
    { "id": "licenses", "run": { "command": "license-check", "stage": "pr" } }
  ],
  "safety": { "enabled": true }
}
```

One merge rule: a later layer wins field by field. Objects merge key by key, a list is
replaced whole, and the lists of entries with an `id` (`standards`, `safety.rules`, `safety.deny`, `safety.secretFiles`) merge by
id: an entry replaces the one with its id, a new id is added, and `{ "id": "licenses",
"disabled": true }` removes an inherited one. A baseline layer's `execution.profiles` add to the
bundled profiles; only the project's own set replaces them.

Each file is validated on its own, and once a baseline layer sets more than switches the merged
result is validated again: an entry limit, a rule id two layers use, a role naming a profile no
layer declares. A file that cannot be read or is invalid is an error naming the layer and the
file, never a fallback to a partial configuration. Commands exit non-zero. Hooks tell the model
that routing is unavailable and let the host continue, except a hook that guards shell
commands (the review package's read-only guard): it cannot evaluate its policy and refuses
every shell command until the file is fixed, in each project the file applies to.

`craft config --root <project>` lists the layers and every value one layer set over another,
including an override that repeats the value beneath it or a `disabled` entry that removes
nothing. `--explain` adds every effective value with its layer; `--field routing` keeps one
field and what lies beneath it.

```text
layers, later wins: bundled < detected < organization < team < user < project
  organization: /etc/craft/organization.json — 3 values
  user: /home/dev/.config/craft/preferences.json — absent
  project: /work/shop/.craft/project.json — 2 values
overrides:
  routing.debtMarkers = false (project) over true (organization), false (bundled)
  standards[licenses] disabled (project) over {"id":"licenses","run":{"command":"license-check","stage":"pr"}} (organization)
```

Layers are defaults, not enforcement: a project can override any of them. Every installed
Craft build reads the same organization and user file, and builds can differ in version, so
a switch or section a build does not know in those two files is left out, not an error:
`craft config` and `craft doctor` name each one, which also shows a misspelled name. A known
field with a value it cannot take stays an error. An unknown field of the project file is an
error for `craft validate`, `craft config` and `craft doctor`; hooks leave it out, read the
rest of the file and name it once when a session starts, so a field a newer build added does
not stop an older one. On POSIX the user
file and its folder must belong to the user, the organization file and its folder to the
administrator or the user, and none may be a symlink or writable by group or others. On
Windows ownership is not checked: keep the organization file where only administrators can
write.

### The organization layer on CI and teammates' machines

A machine without the organization file, such as a CI runner or a teammate's laptop, would see
the project alone. `craft config --sync` previews copying the machine's organization file to
`.craft/organization.json`; `--apply` writes it, to be committed with the project. Where a
machine has no organization file, that copy is the organization layer, so the organization's
standards, checks and safety rules hold in `craft check` on CI and in a teammate's hooks.
Where the machine has one, its own file wins and the copy is only compared with it:

```text
  organization: /etc/craft/organization.json — 3 values
    pinned copy /work/shop/.craft/organization.json differs: CI and teammates without this file use the pin (`craft config --sync --apply` updates it)
```

`craft doctor` reports a copy that differs, `craft settings` lists where each layer was read
from, and `craft route` names the layer of each standard the project does not declare itself.
The copy is repository content like `project.json`: no ownership check, the same field rules
as an organization file, and the project still overrides every value. A machine with neither
file sees the project alone; `CRAFT_ORGANIZATION_CONFIG` can also name a checked-out copy.

A layer file can link [`schemas/layer.schema.json`](../schemas/layer.schema.json) for
completion in an editor: the project schema without the fields that name one repository.

### A team baseline shared by projects

A team keeps its rules and skills in one repository or folder: a `layer.json` with the fields a
baseline file takes, and skill folders under `skills/`. Each project adopts it at a pinned
revision and still overrides what differs.

```text
$ craft baseline --source git@example.com:team/baseline.git
would adopt the team baseline from git@example.com:team/baseline.git at 4f1c…e2 (sha256:9a0b…):
  + setting routing.debtMarkers = true
  + standard commits (anchor conventional-commits)
  + standard licenses (craft check runs: license-check --strict)
  + safety.rules deploy (ask)
  + skill team-review (carries scripts, never run on adoption: scripts/check.sh)
  copy to .agents/skills/team-review
  copy to .claude/skills/team-review
run again with --apply to accept it; nothing was written
```

`--apply` writes the content to `.craft/baseline/`, the pin (`source`, `revision`, `digest`) to
`.craft/project.json`, and each skill to `.agents/skills/` and `.claude/skills/`, the
project skill folders every supported host reads. Commit them: CI and teammates then use the
same layer without reaching the source. Two projects that pin the same revision share the same
layer; each project's own values still win, and `craft config` names the layer of each value.

| Step | Command | What it does |
|---|---|---|
| Adopt | `craft baseline --source <folder or Git URL> [--revision <branch, tag or commit>] [--digest sha256:…]` | Previews every setting, standard, safety entry and skill the content brings in, with the commands `craft check` would run and the scripts skills carry; `--digest` refuses content that does not hash to the digest another project pinned |
| Update | `craft baseline --update [--revision …]` | Previews what changed since the pinned revision: each entry added, changed or removed |
| Remove | `craft baseline --remove` | Previews what goes; the organization, user and project layers remain |
| Status | `craft baseline` | Whether the kept content still matches its pin |

Each writes only with `--apply`, and all at once: the new content is written beside the old
and checked against its digest before the two change places, and a pin that cannot be written
puts the old content back. A Git source is fetched at one commit into a scratch repository and
never checked out, so no checkout filter, LFS download or hook runs; Git asks for no
credentials and the pin stores none (a source URL with a token or password is refused; Git's
credential helper supplies them). A folder source is read as it is and takes no revision.
Every path must stay inside the baseline: a name such as `..`, `.git`, one holding `\` or `:`,
a name Windows reserves, or two paths that differ only by case refuse the content before
anything is written. Files an operating system drops into folders (`.DS_Store`, `Thumbs.db`,
`desktop.ini`) are never content.

Only `craft baseline` reads the source, and only when a person runs it. Hooks, routes and
every other command use the kept copy and check it against the pinned digest on each read:
content that is missing or does not match is an error naming the team layer, never merged in
part. To recover, restore `.craft/baseline/` from version control, or adopt the pin again with
`craft baseline --update --revision <pinned revision> --apply` once a Git source is reachable;
while it is not, the committed copy keeps working.

Adopting content selects guidance; it grants nothing. A team layer may add `ask` and `forbid`
safety rules but not `allow`, which only the project decides. A skill whose front matter asks
the host for tool permissions (`allowed-tools`) is refused, scripts a skill carries are copied
without being made runnable and never run, and no host settings are written.

A skill copy is written only where none exists or where the team's earlier copy still stands.
A project's own skill of the same name, or a copy edited in the project, is kept and named;
removing the baseline also keeps those. The team's `layer.json` can route its skills as a
project would, naming each by its place in the baseline:

```json
{ "skills": { "declared": [
  { "name": "team-review", "path": "skills/team-review",
    "replaces": ["craft-review:review-change"] } ] } }
```

These join the project's own `skills.declared`; a project declaration of the same name wins.
`craft route --explain` names the team as the owner of such a skill.
