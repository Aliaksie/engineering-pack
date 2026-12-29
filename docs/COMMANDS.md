# Commands

Every exported package ships one native executable, `craft`, behind generated launchers:
`<package-root>/support/craft` for POSIX shells (including Git Bash) and `support\craft.cmd` for cmd
and PowerShell. A source checkout runs the same commands through the `npm run` scripts in
`package.json` or as `target/debug/craft` after `cargo build`. No host puts `craft` on `PATH`:
a skill that runs it says where its package root is relative to the skill folder, the session
line a hook gives at start names the package's launcher by its path, and the ticket and work
intake commands start with that path.

`craft --help` lists the commands; `craft <command> --help` prints usage and effects. Routine
receipts are compact; `--json` or `--verbose` returns the full structured result. Failures
carry a stable error `code` with exit status 1; callers branch on the code, never on the
message. Git and `gh`/`glab` are prerequisites only for operations that need them.

A command works on the project named by `--root`. Without it, the project is the nearest
directory at or above the current one that holds `.craft/project.json` or a Git entry, else
the current directory: a command run from a subfolder reads the same configuration and state
as the session around it. A hook finds its project the same way, starting from the directory
the host was opened in where the host names one (Claude Code), else from the directory the
session's shell is in.

No command grants permission. A routing, service or publication plan describes work; it does
not execute or authorize it. No command calls a model, switches models, starts workers,
compacts a host session or posts to a code host.

## Routing and lookup

| Command | Purpose | Effects |
|---|---|---|
| `route` | Intent, paths and risks → guidance loading plan, owners, checks and execution role | Reads configuration; see [routing](ROUTING.md) |
| `standards` | Declared project standards; with `--propose`, the standards the project's existing convention files support; with `--file` or `--commit-message`, the deterministic anchor checks the hooks run (for a Git hook or CI) | Reads configuration and the named files; `--propose` reads fixed root files and writes nothing; exits non-zero when a standard is not met |
| `config` | The organization, user and project layers the settings come from and each value one layer set over another; with `--explain`, every effective value with its layer; `--field` keeps one field. `--sync` previews copying the machine's organization file to `.craft/organization.json` for CI and teammates; `--apply` writes it | Reads the layer files; exits non-zero naming the layer and file when one cannot be used; writes only with `--sync --apply`; see [configuration layers](SESSION.md#configuration-layers) |
| `baseline` | The team baseline a project adopts from a folder or a Git repository at a pinned revision: `--source` previews adopting it, `--update` the pinned source's changes, `--remove` taking it away, each listing every setting, standard, safety entry and skill it adds, changes or removes; without options, whether the kept copy matches its pin | Reads the source only in this command; writes `.craft/baseline/`, the pin in `.craft/project.json` and the skill copies only with `--apply`, all at once or not at all; see [team baseline](SESSION.md#a-team-baseline-shared-by-projects) |
| `check` | The project's declared checks (`modules[].checks`, `standards[].run`, `standards[].match` rules) for the uncommitted changes, `--file` paths or `--all`, run at `--stage` (`step`, `commit` by default, `pr`, `ci`) | Starts the declared commands without a shell, each within its time bound; checks of a later stage are listed as left to it; with `--session` keeps the result in the session's records; exits non-zero when a check did not pass. `--install-hook` previews a Git pre-commit hook running the commit stage and writes it with `--apply`, never over a hook or hook manager it does not own; `--ci-snippet github\|gitlab` prints a CI job pinned to this release |
| `lookup` | Module inventory or owners of paths | Reads configuration |
| `locate` | Batched literal terms in scoped paths → path/line/snippet evidence | Bounded scan; optional task-scoped reuse receipts |
| `context-report` | Selected guidance → paths, hashes, bytes, estimated tokens | Reads package resources; never measures live occupancy |

## Tasks and sessions

| Command | Purpose | Effects |
|---|---|---|
| `task-start` | Bind a task to the session, optionally with repositories and an acceptance contract; `--plan P --ready` claims the plan's next ready task | Writes task state; snapshots selected Git worktrees |
| `task-adopt` | Continue an earlier session's unfinished task in this session; the result includes its resume | Copies its task state and checkpoint; the earlier session is unchanged |
| `task-step` | Record a milestone, evidence and continuation | Writes task state; advances the held plan task |
| `keep-rule` | Keep a rule the user stated for this repository (`--text`), drop one (`--drop <id>`) or list them | Writes the repository's kept-rules record, shared by its worktrees; grants no authorization |
| `task-decide` | Record a decision (what, why, rejected alternatives, by user or agent) on the bound task, or on the session while none is bound, optionally superseding an earlier one | Writes task or session state; grants no authorization |
| `plan`, `plan-create`, `plan-update` | Show, create or change a work plan whose tasks sessions claim with `task-start --plan` | Writes the local plan record and its Markdown view; never reads a tracker |
| `plan-next` | A plan's next ready task and its held, stale, orphaned, waiting, retryable and exhausted tasks | Reads the plan; claims nothing |
| `plan-release` | Return a held plan task to pending | Writes the plan record; removes this session's binding to the task |
| `plan-assign` | Delegate a ready plan task that owns paths to a worker session, in isolated worktrees unless `--shared` | Writes the plan record; creates `.craft/worktrees/<plan>/<task>-<attempt>` on branch `craft/<plan>/<task>-<attempt>`; starts no worker |
| `plan-integrate` | Merge a completed worktree task into the coordinator checkout, hand its conflicts back, `--escalate` or `--discard` it | Clean: one merge commit per repository, worktrees and merged branches removed, nothing pushed; conflicts: merges nothing |
| `plan-envelope` | One plan task's small context: goal, acceptance, owned scope, dependency results, parent checkpoint reference; `--brief` as a worker brief | Reads the plan and the parent holder's checkpoint metadata |
| `session`, `session-advice` | Status and next-action advice from task state and host observations | Reads state; recommendation only |
| `report` | What Craft counted in this repository's sessions over a period (`--since 7d`, `30d` or a date), per kind of finding and per rule, and Craft's own failures by command and reason; see [Across sessions](SESSION.md#across-sessions) | Reads the repository's value ledger and local telemetry |
| `task-decision`, `task-action-check` | Record a user decision on, and revalidate, a review, delegation or compaction | Writes receipts; dispatches nothing |
| `task-feature`, `task-features` | Classify and list feature outcomes for evaluation | Writes/reads receipts |
| `settings` | Effective settings, value origins and the private state directory | Reads configuration |
| `workspace-open`, `-write`, `-promote`, `-release` | Bounded private scratch for the active task | Writes only under private state |
| `state-clean` | Preview, or with `--apply` remove, session directories idle for 14 days, plans completed or abandoned 14 days ago; report open plans and shared family sizes | Reads state; `--apply` removes only what the preview lists |

See [session behavior](SESSION.md).

## Checkpoints

The session's checkpoint is saved automatically and session start injects it. Recovery reports `changeDetection.complete`; `changed: null` means unchanged state could not
be established. See [continuation checkpoints](SESSION.md#checkpoint-and-recovery).

## Services

| Command | Purpose | Effects |
|---|---|---|
| `prepare-services` | Configured bindings and observed tool names → compact operation map | Pure; no discovery, probes or credentials |
| `service-setup` | Git remote, tracker URLs named in the project, setup CLIs on `PATH` and reported MCP tools → proposed `codehost` and `tasks` bindings with their facts | Preview; `--apply` adds only missing bindings to `.craft/project.json` |
| `operation` | Operation, parameters and binding → CLI argv or MCP call plan; with `--response`, a saved `task.read`, `task.search` or `change.read` result → the task, tasks or change in Craft's shape | Pure; reads one input file, no subprocess or network call |

See [integrations](INTEGRATIONS.md).

## Review

| Command | Purpose | Effects |
|---|---|---|
| `review-prepare` | Committed base/head → snapshot with identities, diff, the [issue](ROUTING.md#the-linked-issue) the change implements, the standards and REVIEW.md guides it answers to and the reader's finding bounds | Bounded Git reads; writes a new artifact only |
| `review-check` | Snapshot and review result → structural verdict, with the rules each finding cites and the rules checked and not checked; with `--session`, kept in that session's [change record](ACCEPTANCE.md#change-record) | Reads artifacts; does not judge findings; `--session` writes the revisions and verdict to private state |
| `review-publication` | Checked review, current remote revisions and authorization → comment plan | Reads artifacts; never contacts a code host |
| `review-followup` | Fetched pull request observation → next follow-up status | Reads one file; stores nothing |

See [review](REVIEW.md).

## Acceptance

| Command | Purpose | Effects |
|---|---|---|
| `acceptance-view` | QA, product or architecture view of a contract and its evidence; `--view change --session <id>` the session's [change record](ACCEPTANCE.md#change-record) | Read-only |
| `acceptance-import` | Draft contract from `spec.md`, change-folder and `.feature` [specifications](ACCEPTANCE.md#criteria-from-specifications), each criterion with its file and line | Read-only; writes only the `--out` draft |

See [acceptance contracts](ACCEPTANCE.md).

## Telemetry

| Command | Purpose | Effects |
|---|---|---|
| `telemetry-report` | Retained local events → counts, loss and limits; with `--session`, the session's summary of rotated-out events | Reads the local log and summaries |
| `telemetry-capture`, `telemetry-forget` | Retain or remove an explicit report; `telemetry-forget --summaries` removes every session summary | Writes private state |

See [observability and privacy](OBSERVABILITY.md).

## Project evidence

`project-evidence version|refresh|warm|status|query|backup|rebuild --enable` maintains the
local index of declarations and imports. See [project evidence](PROJECT-EVIDENCE.md).

## Host entry points

These are called by hosts and integrations, not typed by users:

| Entry | Caller |
|---|---|
| `craft hook <host> <lifecycle>` | Generated hook configuration; reads the host payload and writes its wire output ([adapters](ADAPTERS.md)) |
| `craft host-setup --host <host> --package <name>` | Preview native display/configuration choices; `--apply` connects the Claude display on macOS/Linux, preserving existing custom displays |
| `craft permissions --host <host>` | Print optional installation-specific permission rules; never writes host permissions |
| `craft host-observe --host <host> --session <id> --data <event.json> --observed-at <time>` | Record one native usage/compaction event supplied by a connected integration |
| `craft statusline <host> --package <name>` | Host status line or an explicit status read ([installation](INSTALL.md#first-use)) |
| JSON request on standard input (`workers`, `actions`, `control`) | An integration that drives worker, review and compaction phases ([host controls](HOST-CONTROL.md)) |

Without a working bundled executable for the platform, a shell enforcement hook denies and
each package reports itself inactive once when a session starts: to the person on hosts that
show a session-start message (Claude, Codex, Gemini), and to the model on every host, again
after compaction. Its other hooks stay silent.
