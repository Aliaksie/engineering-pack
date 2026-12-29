# Routing

The router is a deterministic lookup, not another model conversation. From an explicit
intent, changed paths, optional risk tags and project configuration it returns which
guidance to load, who owns the code, which checks are declared and how to execute. It runs
nothing.

```sh
craft route --root examples/project --intent review --file services/orders/Order.java
```

Intents: `implement`, `plan`, `review`, `story`, `investigate`, `locate`, `research`,
`status`, `verify`, `explore`, `run-check`. An unknown intent is an error.

`--artifact` names what the request produces when that decides the workflow: `spec-audit`
(assess a specification; `story`) or `adr` (record a decision; `plan`). Without it, `story`
leads with the story workflow and `plan` with change planning. An artifact that does not
apply to the intent is an error. Prompt hints set it from the request.

The result contains:

- a [loading plan](PLAYBOOKS.md): workflow, practices and independent language, runtime,
  framework, layer and provider selections, each with its evidence, plus missing context;
- logical skills (`package:skill`) and conditionally selected references;
- owning modules, their dependents and declared checks (as argv, never assumed to pass);
- execution mode, role and an optional configured model;
- tool plans and missing bindings or skills.

Skill availability is reported as unverified; hosts resolve logical names against what is
installed. `craft lookup --root <project> [--file <path>... | --module <name>]` returns the
module inventory or the most specific owner of each path.

## Project configuration

`.craft/project.json` (every field: [project configuration](PROJECT-CONFIG.md),
example: `examples/project/`) declares modules with paths,
owners, `dependsOn`, checks and stack evidence (`languages`, `runtimes`, `frameworks`,
`layers`, `providers`). Module fields override project defaults; an empty array clears
them. Declare stack evidence per module in mixed repositories. Nothing is inferred beyond
what is declared: TypeScript does not imply Node, Java does not imply Spring.

Risk tags (`--risk timeout`, `concurrency`, `flaky-test`, …) select deeper guidance; they do
not claim a defect exists. `--prompt` adds the risks the request's words name.

## Project standards

`standards` in `.craft/project.json` declares what the project's own standards are and where
they apply. Each entry has an `id` and one source: a `file`, a `folder` of documents, or an
`anchor`, the name of an established standard. Routes show the matching standards by id,
level, source and a one-line `summary`; the content stays in the project.

```json
"standards": [
  { "id": "commits", "anchor": "conventional-commits" },
  { "id": "changelog", "anchor": "keep-a-changelog" },
  { "id": "adr", "anchor": "adr-according-to-nygard", "scope": { "paths": ["docs/adr"] } },
  { "id": "stories", "anchor": "connextra-user-story", "scope": { "paths": ["docs/stories"] } },
  { "id": "domain", "anchor": "domain-driven-design" },
  { "id": "api", "file": "docs/api-style.md", "summary": "REST naming and error envelope",
    "scope": { "layers": ["backend"] } },
  { "id": "migrations", "checklist": ["Backward compatible with the previous release"],
    "scope": { "paths": ["db/migrations"] } }
]
```

A project that declares no standards is held to the ones its existing files state, and
`craft standards --propose` lists them, so the first session needs no configuration and the
first declarations no writing by hand. The scan reads fixed files at the project root, each
up to 256 KiB, and follows no links:

| The project has | Proposed |
|---|---|
| Conventional Commits, Keep a Changelog, Semantic Versioning, MADR, Nygard ADRs or Gherkin named in `AGENTS.md`, `CLAUDE.md`, `GEMINI.md`, Copilot or Junie instructions, or `CONTRIBUTING.md`; a changelog preamble naming its format; a commitlint configuration extending `config-conventional` | The anchor, checked. Decision-record anchors are scoped to the first of `docs/adr`, `docs/decisions`, `docs/architecture/decisions`, `doc/adr`, `adr` that exists, and are not proposed without one |
| A `lint`, `format:check` or `typecheck` script in `package.json` (and the usual spellings) | A `run` standard with the script, through the package manager its lock file names |
| Configuration of rustfmt, Clippy, ESLint, Biome, Prettier, Ruff, Black, Flake8, mypy, Pyright, golangci-lint or RuboCop; a `tsconfig.json` | A `run` standard with the tool's check command, scoped to its language; a package script for the same job replaces it |
| Checkstyle, Spotless, ktlint or detekt configured in the project or named in its Gradle or Maven build | A `run` standard with the build's own task: `./gradlew` when the wrapper is there, else `gradle`, or `mvn`. Not proposed without the build file |
| `go.mod`; a solution or project file (`.sln`, `.slnx`, `.csproj`, `.fsproj`) at the root | `go vet ./...`; `dotnet format --verify-no-changes`. Advised, not run: the file shows the toolchain, not a request for the check. Declare the standard to have `craft check` run it |
| At least 20 recent commits of which four in five have a Conventional Commits subject; a changelog whose release headings already pass Keep a Changelog; two or more numbered decision records that all pass MADR or Nygard | The anchor, checked, with what was observed as its evidence. Never proposed when what exists does not pass the check |
| `CONTRIBUTING.md` (root, `.github/` or `docs/`), `.editorconfig` | A `file` standard, advised; the EditorConfig summary states what `[*]` asks for |

Each proposal carries the declaration to copy and the files, with lines, that support it;
what the configuration already declares is listed apart. Craft never writes the
configuration.

While the project's own file declares no `standards`, every proposal is in effect as the
`detected` layer, beneath the organization and user files: an anchor is checked as a declared
one is, a `file` standard is advised, and a `run` standard is a check `craft check` runs when
it is called. No hook starts a command read from the project's files. A standard of the same
id in the organization or user file wins. Once the project declares a standard of its own,
only declared standards apply: copy the proposals to keep. Any entry counts, a lone
`{"id": …, "disabled": true}` included, so one detected standard cannot be removed alone:
declare the ones to keep. `craft config` shows the layer,
and what the files state never makes a valid configuration invalid.

A format the project keeps without naming it is read from the last 50 commit subjects
(merges left out), `CHANGELOG.md` and the five newest numbered records of the decision
folder. A hook asks Git once per commit the checkout is at and keeps the answer in
`.craft/state/notices/practice.json`; a command you run keeps nothing.

A root that is no repository and has no `.craft/project.json` is read as a workspace: the
scan also reads each direct folder that is a Git repository, at most 16, and holds every
standard it finds there to that folder. The id is led by the folder's name (`api-rustfmt`),
`scope.paths` and files by the folder, and a command runs in it, so a file is routed and
checked with its own repository's standards and not its neighbour's. A commit format is
brought to the workspace only when every member repository has it. A member's standard that
cannot be held at the workspace (two folders whose names give the same id, no room left) is
listed under `skipped` with the reason. State stays in the one
`.craft` at the workspace root. The stop review reads each member repository (its changed
files, and the commits the session made there) and names files from the workspace root; it
does so at any root that is no repository, with or without a `.craft/project.json`. The commit
check reads the newest commit made in the last two minutes among the member repositories. Not
covered there: a member's own `.craft/project.json`, and a repository deeper than a direct
folder.

Otherwise the scan matches names and
configuration files only: it does not parse commands written in prose, does not read nested
packages of one repository, and a file that names a convention in order to reject it is still a match, so read
the evidence. Agent instruction files are read for names but never proposed
as standards, since the host loads them itself.

A session that starts in a project declaring no standards says once how many standards
read from its files are in effect, to the user where the host shows a hook's message
(Claude Code, Codex, Gemini CLI) and to the agent with the command that lists them. The same
set is not named again in any session; a changed set is. `routing.conventionProposals: false`
turns the scan off: nothing is read from the files and nothing is said.

- `scope` narrows where a standard applies: `modules`, `languages`, `layers`, `paths` and
  `intents` (the kind of work: `story`, `plan`, `verify`, `explore`, `review`, `implement`,
  …). Every key given must match; any value within a key matches. Without `scope` a
  standard applies to the whole project. Without files, a standard scoped by place appears
  only for the kind of work it names, so story and decision standards reach product and
  architecture work before any file exists. A `story`, `explore`, `plan` or `locate` request
  writes no code: its prompt leaves out standards with a `run` command or a commit-message
  check unless their `intents` name it. In `story`, `explore` and `plan` work the edit of each
  file lists them.
- `level` is `advise` (named when work reaches the scope), `check` (an anchor's check, or a
  `run` command the agent is told to run) or `review` (a `checklist` shown with the route).
  It defaults from the declaration: `run` checks, checklists review, files advise; an anchor
  is checked when it has a check, reviewed when it has a checklist, advised otherwise.
- Anchors Craft checks are `conventional-commits`, `keep-a-changelog`, `semantic-versioning`,
  `adr-according-to-nygard`, `madr`, `gherkin`, `ears-requirements`, `connextra-user-story`,
  `hexagonal-architecture` and `clean-architecture`; `semver`, `nygard-adr`, `ears`,
  `connextra` and `ports-and-adapters` are aliases. Any other id of the Apache-2.0
  Semantic Anchors catalog, embedded from a pinned commit with its notice, can be named at
  `advise` or `review`: routes show its title, never its text. An unknown name is a
  configuration error, and so is a name Craft declines because models do not agree on what it
  requires (`clean-code`); the error says why. Story and requirement anchors apply to `story`
  work, ADR anchors to `plan` work, unless `intents` says otherwise. The catalog anchors Craft
  adds by default (see Project anchors) show Craft's one-line summary and apply to the kinds
  of work they are added for.
- After a hook sees a file written in an anchor standard's scope, or a `git commit` made by a
  shell command, Craft checks the anchor's required elements without a model and reports
  unmet ones in the same tool result. It never blocks the tool. `keep-a-changelog` reads
  `CHANGELOG.md`, `gherkin` reads `*.feature`, `semver` reads changelogs and package
  manifests; the others read the files under `scope.paths`. With `scope.paths`, those three
  read their own files inside a named folder, and any file a path names exactly. Checks cover
  structure, not whether the content is right, and an ADR's sections are checked in any
  order. A file's finding is reported once per session: a later write that leaves it in place
  reports only what is new, and one fixed and then back is reported again. When the stop
  review runs, a file with reported findings that no longer differs from `HEAD` (reverted
  outside any edit, or deleted) is checked again, and what is gone counts as fixed in the
  session summary.
- `hexagonal-architecture` and `clean-architecture` check module dependencies instead of
  text. Declare each ring or layer as a module with the `dependsOn` it may import. When a source
  file in such a module is written, Craft reports each import that the change adds (compared with
  the file at `HEAD`) and that points into a declared module the file's module does not list.
  Imports that were already in `HEAD`, modules without a `dependsOn` field and imports Craft
  cannot place in the project are never reported. Imports are placed for Rust (crate names
  from the modules' `Cargo.toml`), Go (`go.mod` module path), Java (package path), TypeScript
  and JavaScript (relative paths and the modules' `package.json` names) and Python (relative
  imports, and absolute ones that name a directory in a module). Other languages are not
  checked. A project anchor with `"check": "module-dependencies"` applies the same rule
  without an architecture name.
- `craft anchors` lists the project's and Craft's anchors with the source each name resolves
  to; `craft anchors --search <text>` searches the catalog too, by id, title, category or role.
- `craft standards` lists the declarations with the source of each anchor; `craft standards --file <path>` and
  `--commit-message <file>` run the same checks and exit non-zero when one is not met, for a
  Git `commit-msg` hook or CI. `routing.standardChecks: false` turns the hook checks off.
- A session restored after compaction carries the `check` and `review` standards of its scope
  in `standards`: the session's established work and, for a bound task, the task's files and
  owned paths, selected as for a delegated worker. A bound task's resume carries them too
  when it is adopted in a new session.

## Work from a ticket

When a prompt names a ticket (an issue or merge request URL of a code host, a tracker URL such
as `/browse/SHOP-12`, a key or number the prompt calls an issue, ticket, story or bug, one a
start-work phrase names, as in `start on 164` or `go ahead with SHOP-12`, or a `#164` that no
pull or merge request owns), the prompt hook tells the agent, before any edit, to read the ticket, locate the files the work will
change and state those facts to `craft ticket`:

```sh
craft ticket --ticket https://github.com/acme/shop/issues/12 --criteria clear|unclear|missing \
  --questions 0 --label bug --path src/api/order.ts --path schemas/order.schema.json \
  --host claude --session <id>
```

Craft decides without a model call:

- **confirm** first when the issue read handed with `--issue-data` (see
  [the linked issue](#the-linked-issue)) is finished: its status reads closed, done,
  resolved, cancelled, won't do or similar. The agent asks the user whether the work is
  still to be done; if so, the same command without `--issue-data` decides as below and the
  issue stays linked. The decision's mode is `ask`, with the status as its reason;
- **ask** when the ticket leaves open questions, or carries a label such as `question` or
  `needs-info`;
- **plan first** when the files fall under several modules (top-level folders where the project
  declares none; there a document such as the specification counts with the other files), a file holds a contract (a published schema or interface definition, a
  migration, host hook wiring or CI; `--affects state` names one no path shows), the acceptance
  criteria are unclear or missing, or a label such as `epic` or `needs-design` asks for it;
- **direct** otherwise: one module, no contract change, clear acceptance criteria. For a ticket
  this is a recommendation the user is asked about; work with no ticket goes on without a
  question.

A request about the ticket that changes no code, one whose [intent](#hints-and-guidance-size)
is `story`, `plan`, `explore`, `verify`, `review` or `locate` ("Write user stories for issue
#12", "What acceptance criteria of #12 have no evidence yet?"), is told only to read it, with
the setup's read when there is one. No delivery choice is asked and nothing is recorded, so a
later request to change the ticket still gets the intake.

It prints the line for the user, such as `Craft suggests: plan → implement → review (3 modules,
schema change)`, and the agent's next step on this host. On Claude Code the plan-first offer is
asked with the host's question tool; on a host without one the agent shows the line and asks in
its reply. The question ends with a mark (`[deliver 12]`) and its options are numbered
(`1. Plan first`, `2. Implement directly`), so the agent may ask in the user's language: Craft
knows the question by its mark and reads the answer by its number. Direct work with no ticket
gets the line and no question, and the session keeps that decision with no further command.
The answer also carries the installed guidance for the `--path` files, up to 4 KB of text
(`guidance` in the JSON), so the agent needs no further call for it. A file that does not fit is
named instead (`read`), to be read with those files before the first edit. Neither a repeated
intake nor the edit's hint gives the same guidance again until a compaction. With `routing.editHints` off nothing is named, and work the user is asked about gets
its guidance with the edit.
`craft ticket --accept plan|direct --session <id>` keeps the choice the user made when asked.
Where Craft observes the host's question tool, `--accept direct` is refused until the user
chose it, answered in their own words or wrote a prompt since the question was due; the record
names its source as `host-observed`, `agent` or, for work Craft decided itself, `craft`. A work name written as words (`--work "fix duration padding"`) is
joined by `-`. When the host refuses the intake command, the hint tells the agent to say so to
the user and ask them to run or allow it.

A planned ticket gets a [work plan](SESSION.md#work-plans) named after it (`issue-12`,
`shop-12`) and linked by its reference: the next step gives the exact `plan-create` command,
then asks the agent to show the user the plan and get their approval, unless the user already
approved it. One path records the approval on each host, as its
[planning table](ADAPTERS.md#host-planning-features) says. Where Craft observes the host's
question tool and the session's hooks are seen to run (Claude Code), the agent asks
`Approve plan <id> revision <n>? [<id>@<n>]` with the options `Approve` and `Change the plan`, and the
after-tool hook records an `Approve` answer against that revision with the source
`host-observed`; no approval command is asked for. An answer for a revision the plan has moved
past, another answer or another plan records nothing, and a later `--approve` does not replace
an approval the host observed for the plan as it stands. Elsewhere `craft ticket --ticket
<ref> --approve --session <id>` records that approval against the plan as it stands; it is
refused for a missing plan or one without tasks. Each command approval names its source: `user` when
the session's hooks are seen to run and no agent shell command recorded it, as when the user
runs the command themselves; `agent` otherwise, since the agent's report is its statement, not
evidence that the user answered. Approvals saved by an earlier version read as `unknown`. The
hold's reason, `craft plan --plan <id> --session <id>` and the plans a session start lists name
the source; an approval the agent reported is never shown as the user's. Until then, in that session, every host whose
hooks can refuse a tool (Claude Code, Codex, Cursor, Copilot CLI, Gemini CLI) refuses edit
tools that write a file of the repository, in the project or any of its worktrees, with a
reason naming the next step. Files elsewhere, such as the plan's task list in a scratch
folder, and shell commands are not refused. A turn that ends with repository files a shell
command or script changed while the plan waits names those files and the step that lets work go
on, once per change; files already changed when the user chose to plan first are not named.
Task progress is recorded by `task-step` on every host, since no host's task list is yet
seen reliably by its hooks; no turn-end reminder repeats it. Task progress keeps
the approval; a changed, added or abandoned task needs it again. Choosing `--accept direct`
lifts the hold. Once a session that accepted a plan has changed files, the turn's end names a
review offer for the ticket, once: a review of the commit with `craft-review:review-change` by
a reviewer with a fresh context (see [ADAPTERS.md](ADAPTERS.md#host-planning-features)). The
same ticket in a later prompt of the session is not taken in again.

#### Work picked up without naming a ticket

"Work on the next issue" names none, and a prompt may be in any language. So the pickup is read
from what the agent does. A tool call that reads one issue counts: `gh issue view`, `gh api
.../issues/12`, `glab issue view`, `acli jira workitem view`, `jira issue view`, `az boards
work-item show`, a tracker's MCP tool such as `getJiraIssue`, or the project's configured
`task.read`. What a subagent reads does not, on a host that names the subagent (Claude Code). A list or a search does not. The
session's next change of the repository is then refused, with the `craft ticket` command that asks
the user: a new branch or worktree, an edit, a file a shell command names as written, or a commit.
Reading is never refused. Once a delivery was chosen, only a new branch or worktree after another
issue was read is held, so an issue read for background interrupts nothing. Work for no issue is
named with `--work <name>`, and while an issue read or taken in waits for its choice the user is
asked about that work too. Nothing is held where no one can answer, in a session bound to a task, for
a document (`.md`, `.mdx`, `.txt`, `.rst`, `.adoc`) until it is committed, for a second worktree
at an existing commit or branch, on a host whose hooks cannot refuse a tool, or
for changes a script makes without naming the files, until the next branch, edit or commit.

Work no ticket names gets the same choice: at the first prompt that asks for a change, or, when no
prompt did, at the session's first branch, worktree or edit, named shell write or script that
changed the working tree. It is offered again when a later branch starts other work, and once when
work Craft decided as direct changes another module. A session that already named a ticket or bound a task gets no offer. An edit is not
offered it while a request that changes no code established the session's intent (the story,
decision record or charter it writes is that request's document), nor for a file Git ignores or
excludes; the offer stays for a later change. The agent names the
work and states its facts the same way:

```sh
craft ticket --work parser-quotes --criteria clear --path src/parser.ts --host claude --session <id>
```

A planned change of such work gets the plan `work-<name>` with no reference, and every later
step names it again by `--work <name>`. `routing.ticketOffer: false` turns both offers off.

#### A review before the pull request

When the agent is about to open a pull or merge request of the project's repository, planned or
not, Craft offers an independent review of the branch first. The call is what counts, not the
prompt: `gh pr create`, `glab mr create`, `az repos pr create`, the same through `gh api` or `glab
api`, `git push -o merge_request.create`, or an MCP tool such as `create_pull_request`. A script
that opens one is not seen.

- Where a safety rule asks about the command anyway, as `post-to-code-host` does by default
  ([`safety.outcomes`](PROJECT-CONFIG.md)), the offer is one more sentence in that question: allow
  opens the request without a review, decline leaves time for one. Claude Code, Copilot CLI and
  Antigravity show it to the user; a host that cannot ask refuses the command, and the refusal
  carries the offer.
- Where no rule asks, the call is refused with a question for the user: `1. Review first` or `2. Open it
  now`. It ends with a mark (`[review fix/x]`), so it may be asked in the user's language. It is
  asked once per branch. On a host whose question tool Craft reads (Claude Code), the answer is
  recorded from it; otherwise the agent records it with `craft ticket --review skip --session
  <id>`, which on Claude Code needs words of the user since the offer, and after `1. Review first` a new
  answer to the question.

A review counts when `craft review-check --session` checked it or the agent reported it with
`craft ticket --review done --commit <commit> --session <id>`; the report is the agent's
statement, not evidence. Commits made on the branch after a reported review are not offered
another: the confirmation, or on Claude Code a line to the agent, says which commit the review
covers. A review checked with `review-check` covers only its own commit, and no review counts for
another branch, also one cut from the reviewed branch. `craft ticket` run in a linked worktree
answers for the session of the main checkout when its hooks run there. A run no one can answer is never held, and
`routing.reviewOffer: false` turns the offer off.

### When no one can answer

A run no one can answer, such as `claude -p` or `codex exec`, would end at the plan-first
question with nothing done. Craft tells such a session from what the environment the host
starts it with declares, as the session's own hooks read it at its start (or at its first
prompt), in this order:

1. `CRAFT_UNATTENDED=1`, set by the job that starts the run (`CRAFT_UNATTENDED=0` declares the
   opposite). Codex CLI sends no fact of its own, so `codex exec` jobs declare it; the eval
   image does. OpenCode sends none either: declare it for an `opencode run` that starts its
   own server (`--standalone`, or no server running), whose plugin reads that run's
   environment. A run against a running server reads the server's environment instead.
2. `CLAUDE_CODE_SESSION_ATTENDED=0`, which Claude Code sets in a print-mode run. It counts only
   in a session whose hooks run on Claude Code: another host started from such a run inherits it.

`craft ticket` reads what the hooks recorded for `--session`, never its own environment or a
flag: the agent can set those on its own commands, and its word cannot make a session it shares
with someone unattended. A session with no recorded declaration, a command without `--session`,
or a host whose hooks do not run counts as a session someone can answer, which keeps asking as
above. A session started again with nothing declared, as when a person resumes it, is no longer
taken as unattended. The decision names what it went by as `attendance`.

A small, clear change needs no plan there, as nobody would approve it: with clear acceptance
criteria and one to five files named, `craft ticket` decides direct delivery even when the files
fall under several top-level folders or the agent states an API change. It still plans first when
the project declares the modules the files fall under, when a file holds a contract or another
kind of change is stated, when a label asks for a plan, when a whole folder is named, and when the
ticket already has a plan.

Where no one can answer, a plan-first decision is recorded as chosen and its next step asks
nothing: the agent writes the plan, then either runs `craft ticket --ticket <ref> --proceed
--session <id>` and carries it out task by task, or, when the work needs a decision only
someone else can make, runs `craft ticket --ticket <ref> --stop --reason "<why>" --session
<id>` and ends its reply with the plan, why it stopped and the decision it waits for. The
session's ticket record keeps which, `proceeded` with the plan revision or `stopped` with the
reason. `--proceed` is refused where someone can answer, and it records no approval: a plan
changed afterwards holds edits again. Open questions still block: the agent edits no file and
ends with them. Nothing here allows a commit, a push or a publication.

An intake repeated in the same session for the same ticket with fewer open questions and no
other fact changed (criteria, labels, modules, contracts, issue status) keeps the earlier
block, says `asked again with fewer questions and nothing new` and counts the retry. An answer
lifts it: a prompt, or an answer to the host's question tool, after the earlier intake in a
session someone can answer. So do changed facts. On a host whose hooks report neither, an
answer given in chat reaches Craft only as the facts it changes.

### The linked issue

With a tasks [service setup](INTEGRATIONS.md) (`github`, `github-project`, `gitlab` or `jira`),
the intake also names how to read the ticket: the setup's `task.read` command, such as `gh issue
view 12 --repo acme/shop --json …`, or its MCP tool. Craft never reads the tracker itself. The
agent runs the read and hands Craft the JSON it returned:

```sh
craft ticket --ticket https://github.com/acme/shop/issues/12 --issue-data issue.json --session <id>
```

With the read configured, the prompt hook asks for it first and for only what it cannot show:

```sh
craft ticket --ticket https://github.com/acme/shop/issues/12 --issue-data issue.json \
  --questions 0 --host claude --session <id>
```

Craft takes the issue's labels and state from the read, its acceptance criteria as clear when
the body lists them under an acceptance heading (`Acceptance`, `Acceptance criteria`, `Done
when`, `Definition of done`), and the paths from the files and folders the title and body name
that Git tracks at `HEAD`. `--criteria`, `--label` and `--path` still add to them; stated
criteria replace the read's. The result's `facts` names where each fact came from (`tracker`,
`git`, `agent` or both) and tells a field the tracker returned empty (`"value": []`) from one it
could not give (`"unavailable": "the tracker's read holds no labels"`, `"no tracker read"`). When
the body lists no criteria, nothing is decided yet: the result asks for `--criteria` alone
(`"ask": ["criteria"]`) and the issue stays linked.

Craft keeps the issue's id, title, status, URL and the acceptance criteria its body lists for the session, from the same translation
`craft operation --operation task.read --response` gives; a response for another issue is refused. The task the session starts
carries it (`task-start` prints it and `craft session` shows it), as does the snapshot
`review-prepare --session <id>` writes and the publication plan made from it. `task-start
--issue <ref>` and `review-prepare --issue <ref>` name another issue; a plan task carries the
ticket its plan links. An issue Craft was not handed is carried by its reference alone. A task tied to the issue and
started without a contract takes the issue's criteria as its required contract, which every
`acceptance-view --session` reader sees (see [ACCEPTANCE.md](ACCEPTANCE.md#criteria-from-a-linked-issue)).

## Stop review

When a turn ends after the session changed files, Craft reviews those files once and, where
the host can continue a turn from a stop hook (Claude Code, Codex, Copilot CLI, Gemini CLI,
Cursor), holds the stop with one summary the agent addresses before reporting done:

- module dependency findings (above) for imports the changes add;
- anchor check findings (above) for a changed file the session was not told about when the
  file was written: a file a script, generator or formatter wrote passes no edit hook, so its
  check runs here;
- test changes that weaken what the suite checks, unless `routing.testHonesty` is false.
  They are read in test code only: a file that is a test by its folder or name, or what
  follows `#[cfg(test)]` in a Rust file, against the stop's base. Each names its file and,
  except for a deleted file, its line:
  - `skipped-test`: a skip or focus marker added (`it.skip(`, `xit(`, `#[ignore]`,
    `@Disabled`, `@pytest.mark.skip`, `t.Skip(`, `it.only(`, `fit(`, …);
  - `removed-test`: fewer test declarations in the file than before (`#[test]`, `it(`,
    `def test_`, `@Test`, `func Test`, …);
  - `removed-assertion`: fewer assertion lines than before, outside a removed test;
  - `loosened-assertion`: an assertion commented out, or one that compares with an expected
    value (`assert_eq!`, `toEqual(`, `assertEquals(`, `==`, …) replaced in the same place by
    one that does not (`assert!(x > 0)`, `toBeDefined()`, `assertNotNull(`, …);
  - `changed-expectation`: an existing assertion of the same expression, in the same test, with
    another literal as its expected value. The finding gives the new and the old value. It is
    often right, as when the requirement changed, so it asks for a look and says nothing about
    which value is correct. The expected value is the matcher's argument in
    `expect(actual).toBe(literal)` and `assertThat(actual).isEqualTo(literal)`. Rust's
    `assert_eq!(left, right)` names neither side, and other equality assertions differ in
    their order, so there it is the only one of the two operands that is a literal; with two
    literals or none, nothing is reported. In a chain of matchers only the last one is read. A
    changed message, layout or quote style is no finding, nor is an expected value held in a
    variable or a table of cases, nor one in a test that got another name. A renamed test
    still counts as the same one when its name only follows the value (`gives 1h 00m` to
    `gives 1h 0m`), or when the old name is gone, the new one is new, and either another of its
    assertions stayed as it was or the assertion calls something with a literal argument;
  - `deleted-test-file`: a test file that declared tests deleted, in the worktree or in a
    commit the session made.

  A test or assertion moved within its file is no finding, nor is a spelling inside a string
  literal or a comment. A runner or assertion library the tables do not name is not reported.
  These count as weakened tests in the [session summary](SESSION.md#session-summary);
- debt markers the changes add, when `routing.debtMarkers` is true: a
  TODO/FIXME/XXX/HACK comment and a lint or type-check suppression (`eslint-disable`,
  `@ts-ignore`, `# noqa`, `#[allow(`, `@SuppressWarnings`, …); while `routing.testHonesty` is
  false, also a skipped or disabled test and fewer assertion lines than the change removed.
  Text inside a string literal or a Markdown code span on the same line is not a marker.
  Commented-out code is not detected;
- the [change record](ACCEPTANCE.md#change-record): its unmet steps, when the session reported
  its task complete while steps the project requires of the change are unmet or reported a
  result Craft observed otherwise. It is said once per state of the record, also at a turn
  that changed no file, as when a test run fails after the report;
- the declared `review` standards whose scope the changed files fall under, with their
  checklist. A standard with `when` is listed only when a changed file in its scope holds one
  of the named facts, read from the lines the change adds and removes against the stop's
  base: `behavior` (a line other than a comment or blank line in a file that is not a test,
  by its folder or name; a comment is read in the file's language, so `#[derive]` in Rust or
  `*p = 1;` in C is code, and in a language Craft does not know no line is a comment), `structure` (an import resolved into another declared module, a
  new top-level folder, a new file in a language its module does not declare) or `prose` (an
  added comment line or document line, or a file in a commit the session made). A change
  too large to compare holds `behavior` and `prose`.

Only files whose content changed since the session started, or since the previous stop, are
reviewed, whichever tool wrote them: uncommitted changes, and files in commits made since
then, so work committed before the turn ends is still reviewed. Markers are those added since
the commit the previous stop saw. Uncommitted work from before the session is not reviewed,
and neither are commits that arrived another way: after a pull, a merge, a checkout, a rebase
or a reset, the stop takes nothing from the commits in between. On Claude Code and Codex,
whose hooks see every tool call, an uncommitted file counts only when it was last written
while one of the session's tool calls ran (a subagent's run is one call; on Windows a command
that keeps a file's old modification time, such as `cp -p`, is not seen): another session
editing the same checkout meanwhile, or a person editing by hand, is not this session's
change. On Claude Code the user sees the summary too, as the hook's message. One stop
reviews at most 64 files. A finding or review item is
said once per session, and a stop is never held while the host is already continuing a held
one. Nothing is enforced: the agent fixes or tells the user why not. The review runs only
when the project reports debt markers, declares a `review` standard, checks module
dependencies or checks files against an anchor; `routing.stopReview: false` turns it off.

## Test runs

When the agent runs a test command through the host's shell tool (`cargo test`, `node --test`,
`pytest`, `python -m unittest`, `vitest`, `jest`, Maven, and wrappers such as `npm test` or
`npx`, also as Windows `.cmd`, `.bat` or `.exe` and `py -m`), Craft reads the runner's summary
line from the tool result the host reports and keeps the verdict for the session with the
source digest of the tree it ran on:

- `failed` when the exit code says so, when the summary counts failures, or when no test
  executed (`zero-tests`: a filter matched nothing, tests were skipped by a flag;
  `all-skipped`), whatever the exit code;
- `unknown` when the output carries no summary Craft recognizes (another runner, output cut
  before the summary, `cargo test --no-run`), or the host reports a failed call with neither
  summary nor exit code (`tool-failed`); never `passed`. Output the command piped into a
  filter (`| tail -5`, `| grep`, anything but `tee` or `cat`) may show only the last of several
  summaries: from it a shown failure still fails the run, anything else is `unknown`
  (`cut-output`);
- `passed` only with at least one executed test and no failures.

A run that checked nothing (no executed test, or `unknown`) neither confirms nor contradicts
an earlier run: the test status of a tree is its latest decisive run (passed, or failed with
failures or a failing exit), and only the latest run when none decided. A failed run decides
until one that covers it passes on the same tree: the same command, or the same one with
fewer test filters, so a pass of other tests does not hide it. A tool call the host reports
twice with the same id is one run. A run that exited
cleanly without executing a test is reported in the same tool result where the host shows
tool context. A resumed task names the test status of the current tree, or `not-run` when the
tree changed since. Claude Code reports a failing command as `PostToolUseFailure` and keeps a
long output in a file whose end Craft reads for the summary; Codex passes the output without
an exit code, so its summary alone decides; Gemini CLI's shell result text is read the same
way. A result with neither output nor a failing exit code and an interrupted call record
nothing. A call Claude Code moved to the background records nothing when it starts; its run is
recorded, for the tree it started on, when the host's `<task-notification>` for it reaches the
prompt hook. A result that never arrives, or a background call on another host, leaves the
tests unobserved: run them in the foreground. `routing.testRuns: false` records no run, reports no
run that executed nothing and leaves test status out of a resume; evidence for a `check`
criterion then comes from `craft check --session`. With no run observed, an
acceptance record is not filled from one and a declared pass is not checked against one: a
`task-step` that says verification passed is recorded as the agent states it, and verifies no
[`check` criterion](ACCEPTANCE.md#coverage). With runs
observed, that step, and any completion, is refused while the test status of the current tree is `failed`, which
includes a tree whose latest run executed no test and no run decided; when that status is
`unknown`, the pass is recorded as stated.

## Project checks

`craft check` runs the commands a project declares: the `checks` of the modules that own the
changed files and the `run` command of each `check` standard whose scope covers them. The
changed files are the uncommitted ones, or those named with `--file`; `--all` takes every
declared check, as a CI job on a clean tree needs. `--base <ref>` adds the files committed
since the ref's merge base with `HEAD`, so a pull request's whole change is in scope:
`craft check --stage pr --base origin/main`. The changed files are read from the project's
own folder when its root lies below the top of the repository, and from each member
repository at a workspace root, named from the project root either way. A module check runs
in the module's path, a standard's command in its `cwd`.

An argument that is exactly `{changedFiles}` becomes the changed files the check covers,
named from its directory: the module's files for a module check, the files in the standard's
scope (and below its `cwd`) for a standard's command. A deleted file selects the checks
but is not passed. A formatter or linter then reads only
what changed: `{ "command": "npx", "args": ["eslint", "{changedFiles}"] }`. A check with no
such file is `skipped` and runs nothing, so a run of only skipped checks is `nothing-run`. A
list longer than 64 KiB is not passed: the check is `not-started` (`argument-bound`) and
`--file` narrows it.

Each command may name a `stage`: `step`, `commit` (the default), `pr` or `ci`. A run at
`--stage commit` executes the `step` and `commit` checks and lists the others as
`left-to-pr` or `left-to-ci`. A check left to a later stage, one that could not start
(`not-started`), one ended at its time bound (`timed-out`, 600 seconds unless
`timeoutSeconds` says otherwise) and a test command whose runner summary executed no test are
never reported as passed. A run in which no check was executed is `nothing-run`, not
`passed`.

```json
{
  "modules": [
    { "name": "api", "path": "services/api", "checks": [
      { "command": "cargo", "args": ["fmt", "--check"], "stage": "step" },
      { "command": "cargo", "args": ["test"] },
      { "command": "cargo", "args": ["test", "--features", "slow"], "stage": "ci", "timeoutSeconds": 1800 }
    ] }
  ]
}
```

The result carries the source digest of the tree the commands ran on, its `content` identity
(`HEAD` and the bytes of every uncommitted file, staged or not), and `treeChanged` when
a command (a formatter, a code generator) changed it. Output is shown only for a check that
did not pass, from its end. With `--session` the run is kept in the session's records, and a
test command among the checks counts as an observed test run. Commands start without a shell,
exactly as declared, and only from this command: no hook runs them.
`routing.projectChecks: false` makes `craft check` run nothing and say so.

A `git commit` the agent runs waits for these checks. While a declared check of the `commit`
stage (or the `step` stage) covers a changed file, the host's before-tool hook refuses the
commit until a `craft check --session <id>` run at the commit stage or later passed every such
check on the current files; the refusal names the command, and the failed checks once a run
on these files failed. A file changed after the passing run holds the next commit again.
Staging alone does not: once nothing is unstaged or untracked, the commit takes the working
tree the run checked, so a run with the same `content` counts. A partly staged tree still
needs a run on it. Checks read the working tree and a commit takes the index, so a covered
file that changed after it was staged holds the commit, also after a passing run and behind
`craft check && git commit`: stage it, or set the later edits aside with `git stash push
--keep-index`, and check again. `git commit -a`, a commit that names the file and a `git add`
of it earlier in the same command take the current content and are not held for this. A command counts as a commit when one of its simple commands is `git
commit`; text in quotes or a here-document only names it. A commit runs in the project's
repository unless an earlier `cd` or `pushd`, or its `git -C`, names another one: a scratch
clone's commit is not held. A variable the command sets once to plain text
(`S=/scratch/repo; cd $S`) is read, and a directory change inside a subshell ends with it. A
directory the text does not name, such as an unset variable, one set by a command
(`S=$(mktemp -d)`) or `cd -`, counts as the project's and is judged at the project root. A commit that runs only after
`craft check` passes, joined to it by `&&` in the same directory, such as `craft check
--stage commit && git commit`, is not held: the check's exit stops it. A check of an earlier
stage or of another root does not count, nor does one of named files only (`--file`) while a
changed file the check covers was left out; the refusal names those files. A run that named
every covered file counts as a full one. A run an earlier release stored does not say what it
took, so it does not count: run the check again. The hook only reads the changed
files, the session's check runs and the tree and content digests; it starts no command. It
needs a session id and a host whose hook can refuse a command (Claude Code, Codex, Cursor,
Copilot CLI, Gemini CLI). Commits made outside the agent are not seen.
`routing.commitGate: false` lets every commit through.

A commit in a linked worktree of the repository, named by `cd`, by `git -C` or by the call's
working directory, is judged on that worktree's changed files and on the session's `craft check`
runs there; the refusal names the command with `--root`. Another checkout's changes neither hold
it nor let it through, and a command that commits in two checkouts must satisfy each. The
worktree's own `.craft/project.json` applies. A worktree without that file, or whose file
declares no check `craft check` runs, takes the main checkout's configuration, for `craft check`
there too. A worktree's `routing.commitGate: false` does not switch off a gate the main checkout
has on: set it in both.

The same declaration gates commits made outside the agent and pull requests:

- `craft check --install-hook` previews a Git pre-commit hook that runs
  `craft check --stage commit` (with `--root` for a project below the top of its repository);
  `--apply` writes it to the repository's hooks directory. A check that does not pass stops
  the commit; `git commit --no-verify` skips it. Craft writes its own hook only: where husky,
  lefthook or the pre-commit framework manages the hooks, `core.hooksPath` is set or another
  pre-commit hook is in place, it prints the line or entry to add there and writes nothing.
  The hook runs the installed Craft by its path; after Craft moves or updates, it lets the
  commit through, says the checks did not run, and `--install-hook --apply` points it at the
  current install. A workspace root is refused: install it from each member repository.
- `craft check --ci-snippet github` or `--ci-snippet gitlab` prints a CI job for pull or
  merge requests. It downloads this Craft release's Linux runtime, verifies it against the
  release checksums (and its attestation on GitHub), and runs
  `craft check --stage ci --base origin/<target branch>`. The job needs the tools the declared
  checks run; the snippet says where to add them. Nothing is written.

### Declared rules

A standard with `match` is a rule Craft checks itself, without a command or a model. It
selects files by `match.files` and the standard's `scope`, and finds one of three things:

| Rule | Finding |
|---|---|
| `forbid` | an added line matches the pattern (a forbidden import or API) |
| `require` | the file does not match the pattern (a required header) |
| neither | any change to a selected file (a protected path) |

```json
{ "id": "no-axios", "severity": "error", "message": "Use web/src/net instead of axios",
  "match": { "files": ["web/**/*.ts"], "forbid": "from ['\"]axios['\"]" } }
```

`craft check` runs every rule whose files changed, at every stage, so the commit gate, a Git
hook installed with `--install-hook` and a CI job from `--ci-snippet` run the same rules on
the same files. A forbidden pattern reads the lines the change adds against `HEAD`, or
against the merge base of `--base`; the same content against the same base gives the same
findings wherever it runs. A pattern matches one line at a time; `require` reads the whole
file, with `^` and `$` at each line's ends. A new file, `match.lines: "all"` and
`craft check --all` read every line; `--all` changes no file, so a protected path finds
nothing there. A rule with an `error` finding fails the run; `warn` and `info` findings are
reported with it. Each finding names the rule id, the file and line, and the message, never
the file's content. A pattern rule never reads a file that commonly holds secrets, and lists
a file over 512 KiB or not UTF-8 text as not read, which fails an `error` rule; a protected
path reads no content, so it also guards those files. `routing.standardChecks: false` turns
rules off with the anchor checks.

The same rules run in the session and only report there. A file the agent edits is checked
against `HEAD` at once, and the tool result carries the findings `craft check` would give it
at that moment. The turn-end review checks every file the turn changed, including files a
shell command wrote, and lists each finding the session has not heard, with its severity. A finding is
said once per file until a later check no longer finds it; the commit gate, the Git hook and
CI are where an `error` finding stops the work.

A rule that needs judgement is not a pattern: declare it as a `review` standard with a
`checklist`, and the stop review and code review list it.

## Project anchors

`anchors` in `.craft/project.json` adds the project's own anchors, or changes Craft's:

```json
"anchors": { "catalogs": [".craft/anchors.json"], "disables": ["testing-pyramid"] }
```

```json
{ "anchors": [
  { "id": "acme-adr", "title": "ACME decision record", "check": "nygard-adr",
    "checklist": ["Owner named"], "intents": ["plan"] },
  { "id": "keep-a-changelog", "summary": "Our changelog: releases by date", "check": "keep-a-changelog" }
] }
```

- `catalogs` lists up to eight project-relative files, read in order. Each entry has an `id`
  and a `summary` or `title`; optional `checklist`, `check`, `intents` and `targets`. A
  missing or invalid file is a configuration error; hooks then run no checks.
- An entry with the id of a Craft or catalog anchor, or of an alias, replaces that entry
  whole: a project may give `clean-code` its own meaning, and an entry without `check` is no
  longer checked. A later file replaces an earlier entry with the same id.
- `check` names one of Craft's checks or an anchor that has one, so a project's own name can
  reuse it. Without `targets` a check reads the files Craft's anchor for it reads.
- `defaults: true` turns on the anchors Craft adds by kind of work; they are off unless a
  project turns them on. A default is advised, with Craft's one-line summary, and never
  checked. Any declared standard for the kind of work (through `scope.intents` or its
  anchor) replaces all defaults for it, so a project that declares `madr` for `plan` is not
  told about Nygard. An anchor the project already names, or lists in `disables`, is not
  added. A name in `disables` must resolve.

| Kind of work | Craft adds |
|---|---|
| `implement` | `conventional-commits`, `kiss-principle` |
| `plan` | `adr-according-to-nygard` |
| `story` | `invest`, `moscow` |
| `verify` | `bdd-given-when-then`, `testing-pyramid` |
| `review` | `testing-pyramid`, `kiss-principle` |

## Project skills

`skills` in `.craft/project.json` tells routes which of the project's own skills to
recommend. Hosts already list every skill in their project folders; Craft does not load,
inject or hide them, it only decides what a route names.

```json
"skills": {
  "declared": [
    { "name": "team-review", "path": ".claude/skills/team-review",
      "replaces": ["craft-review:review-change"] },
    { "name": "release-notes", "path": ".agents/skills/release-notes",
      "scope": { "intents": ["implement"], "paths": ["CHANGELOG.md"] } }
  ],
  "disables": ["craft-engineering:react-engineering"]
}
```

- `path` is a skill folder at the project root in one of the folders hosts read:
  `.claude/skills` (Claude Code, Copilot CLI, Cursor), `.agents/skills` (Codex, Copilot CLI,
  Cursor, Gemini CLI, Junie), `.github/skills` (Copilot), `.cursor/skills`, `.codex/skills`
  (Cursor), `.gemini/skills` (Gemini CLI), `.junie/skills` (Junie). Craft reads only the
  front matter of the declared `SKILL.md`; its `name` must equal `name`.
- `replaces` puts the skill where a route would name those package skills; `scope` (as for
  standards) narrows that, or on its own adds the skill to matching routes. A declaration
  needs one of them. Routes name the skill `project:<name>`; hosts are shown the bare name.
- A host that does not read the declared folder uses a copy of the skill in a folder it does
  read, with the same folder name and front matter `name` (`.agents/skills/team-review` for
  Codex, `.claude/skills/team-review` for Claude Code); `skillSources` names the copy used.
- When the current host reads neither, or the `SKILL.md` is missing or names another skill,
  the route keeps the package skill and says why in `missing`, for example
  `project:team-review unavailable: claude does not read .agents/skills; mirror the skill to
  .claude/skills/team-review; routed craft-review:review-change instead`.
- `disables` removes package skills from routes. A host may still list them: Craft never
  edits host configuration.
- Conflicts are configuration errors, never merged: two declarations replacing one package
  skill, or a package skill both replaced and disabled.
- A route that a declaration changed carries `skillSources`: each project skill with its
  path and what it replaces, each unavailable one with the reason, and each disabled
  package skill. Telemetry records package skill names only.

### Where guidance came from

`craft route --explain` adds where each item of the route came from. `--prompt "<text>"`
routes request text the way the prompt hook reads it, instead of naming `--intent`:

```sh
craft route --prompt "review the billing change" --file billing/invoice.ts --host claude --explain
```

```text
intent review (from the prompt)
standards:
  commits (check) from the organization layer; every change
  api-review (review) from the project layer over organization; scope {"paths":["billing/"]}
  licenses: disabled by the project layer over organization
skills:
  craft-review:review-change: replaced by project:team-review
    why: skills.declared team-review replaces it
    to change: remove the declaration from skills.declared to route the package skill again
    copy: .claude/skills/review-change (project, differs from installed package)
    upgrade: the host's plugin installer replaces it inside the plugin; copies in skill folders stay as they are and are listed beside it
  project:team-review: routed, listed as team-review
    why: skills.declared team-review replaces craft-review:review-change
    copy: .claude/skills/team-review (project)
    copy: ~/.claude/skills/team-review (user)
    host: claude runs the user copy ~/.claude/skills/team-review; the project copy is not used under this name
    upgrade: the project owns it; a package upgrade does not touch it
host rules for claude: documented (https://code.claude.com/docs/en/skills)
```

- Standards and safety entries name the layer that set them (`bundled`, `detected`,
  `organization`, `user`, `project`) and the layers they hid, as `craft config --explain`
  does, with the scope that selected them. A standard no layer declares is one of Craft's
  defaults for the kind of work (`craft-default`). A standard a layer disabled is listed
  with that layer.
- Each skill the route names, replaced, disabled or could not use has a status (`routed`,
  `replaced`, `disabled`, `unavailable`, `not-installed`), why, and what to change: remove
  the `skills.declared` entry to get the package skill back, remove it from `skills.disables`
  in the layer that set it, or declare a project skill with `replaces` to select another
  one. A replacement the host cannot read keeps the package skill and gives the reason.
- Copies are the `SKILL.md` files under the skill's name in the project skill folders the
  host reads and in its user skill folders: `~/.claude/skills` for Claude Code and
  `~/.agents/skills` for Codex. A third-party `SKILL.md` you reviewed and placed there is
  listed like any other copy. Craft reads only these files, to name and hash them.
- Where a host documents a rule, the explanation applies it. Claude Code runs a personal
  skill over a project skill of the same name, and a skill named like one of its built-in
  commands or bundled skills replaces it, while the built-in's aliases still run. Codex lists
  every skill of the same name. Codex documents no rule for a skill named like its system
  skills (`skill-creator`, `skill-installer`), so that resolution is unknown. Every other host
  has no recorded rule, and its resolution is unknown.
- A copy of a package skill is compared with the installed package. Craft finds the package
  beside the running launcher, or at `--bundle`. The comparison is the same, differs, or
  not compared when no installed package was found. On a host with plugin names, upgrading
  replaces the skill inside the plugin and leaves copies in skill folders as a second skill.
  On a host that reads a merged overlay, merging the upgraded overlay replaces the project
  copy and any local edits in it.
- The route is Craft's prediction from declarations. A host-owned install stays under its
  installer. The explanation installs nothing, runs nothing and grants no permission. It
  claims no activation the host has not shown.

## Intents with special scope

- `verify` selects testing-only work. `--verification-mode manual|automation|test-code`
  distinguishes observations, existing checks and requested test changes; none selects
  product-code changes.
- `explore` selects a bounded manual testing charter, without assuming a repository,
  runner or browser.
- `run-check` plans the declared module commands for the affected paths; they stay
  `not-run` until someone executes them.
- `locate` selects only `craft-engineering:locate-code`.

## Lookup

```sh
craft locate --root <project> --path src --term Handler --term configKey --max-matches 20
```

One bounded scan for all literal terms. In a Git worktree, Git's own text search first names
the files that contain a term, so file, byte and match bounds are spent only on those and the
file set equals what `git grep` finds. It respects Git ignores and skips symlinks, binary and
oversized files. It prints path, line and snippet evidence as text, lists the matching files
whose lines no longer fit the match bound, and reports truncation and skips; `--json` prints the
full receipt. It neither classifies definitions nor proves absence. Session reuse is described
in [sessions](SESSION.md#lookup-reuse).

## Delegation and model advice

`--delegate` selects a configured worker role only when both the role and the host enable
it. Roles map to logical profiles, and profiles map to exact model names per host in
`execution`; nothing vendor-specific is built in. Routing never starts a worker. Brief a
worker with scope, evidence bar, affected files and return shape, never the whole
conversation. Isolate concurrent writers in separate worktrees; the coordinator owns review
and integrated checks. `efficiency.delegation.maxWorkers: 0` disables worker plans.

When the host starts a subagent itself (Claude Code and Codex `SubagentStart`, Copilot CLI
`subagentStart`), the subagent receives the project standards of the delegating session's
work as context: the kind of work the session established with the files it was routed to,
and the files and owned paths of the task bound to the session. Hosts do not pass the delegated
prompt, so nothing is guessed from it; a session with no established work and no bound task
adds nothing, and so does a project without standards. The delegating instructions still
define the subagent's task. Cursor's subagent hook cannot add context, and Gemini CLI and
JetBrains have none. `routing.workerStandards: false` starts subagents without them.

```sh
craft model-advice --root <project> --data request.json
```

`model-advice` recommends a configured profile for `host`, `role`, `task`, `revision`, and
optionally `capabilityClass`, `currentProfile` and `attempts`. Profiles declare capabilities,
`maxAttempts` (1–5, default 3), `class` (`economical|standard|strong`) and `escalateTo`.
Only quality failures on the same task and revision count toward escalation. A
`permission-denied` or `tool-unavailable` attempt stops advice until it is resolved. Without
a chain, advice stops rather than inventing a stronger model. Session status, `task-start`
and guidance do not offer it; it answers only when run.

## Hints and guidance size

Prompt and edit hooks add compact routing hints (`routing.promptHints`, `routing.editHints`;
with `promptHints: false` a request still establishes the session's intent, unshown). A prompt hint names
the intent its request leads with ("Can you fix…", "Where is…", "Write tests for…"); a
change request turns a lookup or a test request into `implement` ("write a failing test,
then fix it" is a change, not testing-only work), and statements, chat or questions
about the conversation get no hint. Where a result goes ("write them to `ANSWER.md`") never
decides the intent, what someone else wants ("a teammate wants to change…") is context
while the question they asked is the request, and text pasted after a question that names
no request does not decide one either. Text the host relays into a prompt (a
`<task-notification>`, `<agent-message>` or `<system-reminder>` block) is not the user's and
is left out, and a prohibition ("do not repeat work that is already complete") is never a
request: a prompt with nothing else gets no hint and keeps the session's intent.

A question needs no command name. These read as the work that answers them:

| Question | Intent and guidance |
|---|---|
| "Can I approve this story?" | `story`: undecided rules first, no unconditional verdict |
| "What does changing the limit affect?", "$75 instead of $50, what would that affect?", "is it safe to remove this endpoint?", "which rules changed?" | `investigate` with `change-impact` |
| "This used to work", "it stopped working" | `investigate` with `regression` |
| "How do I reproduce this by hand?" | `explore`: steps someone without the code can follow |
| "Can I trust these tests?" | `verify` with `test-credibility` |
| "Errors went up after the deploy, should we roll back?" | `investigate` with `rollout` or `rollback` |
| "Is this PR safe to merge?", "can these two changes ship together?" | `review` |

One shared word is not enough ("can I trust this website?" gets no hint), and an unusual wording
gets none. An instruction after the question is the request: "is my change ok? If not, fix it" is
a change. A change to something that exists, stated as a wish and followed by a question about its
effect ("I want to raise the limit. What does it affect?"), is answered first. The words are English and matched deterministically;
an unrecognized request simply gets none. A lookup prompt gets a hint only when the hook
answers it (below): a hint that merely pointed at a command cost the model one or two turns
more than its own search. An answered hint also carries `lookup`: the `craft locate` command
of the runtime that answered the hook, rooted at the project, and the questions it can ask,
for a search beyond the answered question. It names no skill: a lookup should not cost
reading the skill, package instructions and setup first.

A change request (`implement`) gets no prompt hint either, unless a task is bound, the route
reports a missing input or the hook answers a lookup in it. Its skill names sent models to read
every skill before a one-line fix, at 1.76 times the tokens of the same fix without Craft. The
request still establishes the session's intent, so the first edit's hint names the standards,
project skills and references for the edited scope where the change happens. `craft route` names
the guidance of a change too: "find out why and fix it" selects the debugging reference.

A hint is a few lines to act on, not a list of skills: in recorded sessions agents followed a
concrete next step every time, such as a command `craft ticket` gave, and opened none of the
skills a hint named, not even a single workflow skill named as the next step. A prompt hint
names `next: open <skill>` only when the route's `next` is the project's own skill that
replaces the intent's workflow; a package's workflow skill stays in `craft route`, and an edit
hint never has a next step, since the edit is already the work. A hook answer and its `lookup` come next, ahead
of anything the configuration can lengthen: a hint over the host's limit is cut from its end.
Then each `step:` of the selected guidance: one concrete action a catalog entry carries, with the
file to read for the rest, by its path in the installed package where the hook finds one. The
prompt's own words name the risks that select it: a failure to investigate ("fails", "wrong", an
exception) gets the check that tells two causes apart, a flaky test the comparison of a failing
and a passing run, a replaced or rewritten implementation ("replaced", "still compatible") the
comparison of baseline and candidate on the inputs callers send, and a verification request
the verification step. A request that only asks to explain gets none, and a review is not
routed by the failure it reads about. A prompt that names a skill itself (`/testing-engineering`,
`craft-engineering:testing-engineering`, "the testing-engineering skill") chose its guidance and
gets no step. A step leaves with its guidance: not offered when its package is not installed or
the project's own skill replaced the one it belongs to. A step the session was shown is not
sent again, nor its reference, until a compaction or a new session (on Claude Code and Codex a
resumed session is not a new one); a hint left with nothing new
is not sent. Where hooks show no context, `craft route --prompt "<request>"` gives the same
steps, and `--explain` says which entry and selector chose each.
The project's own skills for the scope follow.
Each standard is one line with what keeps it: a `run` standard's command and the
`craft check --stage` that runs it, the anchor a `check` standard is checked against, a
`review` standard's checklist; a rule declared with `match` gives its `message` and severity,
and a standard with no text at all is its id alone. `read:` lists references, each by its file
in the installed packages where the hook finds one, whatever layout the host installed (a
plugin cache, or a project overlay's `packages/<package>/skills/<package>-<skill>/`), else by
its logical name; `craft route` gives the same files in `paths`. The rest of the route (modules,
missing inputs, a delegated execution, the task) stays as one JSON `data` line. The package's skills and the default `main` execution are left out; `craft route`
still reports them. A hint with nothing to say beyond its intent is not sent.

A hook hint names only skills and references of packages the host installed. The hook looks
beside the package it runs from: the other packages of the same marketplace in a plugin cache
(Claude Code, Codex), except those the host's settings turn off, or the package folders of a
project overlay. Skills of other packages leave the route and appear in `skillSources` with
status `not-installed`; the route reports `skillAvailability: "installed-packages"`. The
project's own skills stay. A route left with no skill says nothing unless it carries a
standard, a bound task or a missing input. `craft route` on the command line does not look
and reports `not-verified`.

When the prompt asks who calls one code name or where it is declared ("which methods call
`Policy.apply`?", "where is `apply_discount` defined?"), the prompt hook runs that lookup
too, refreshing Project Intelligence for at most one second per prompt (the declaration check
for callers runs only on a result that could answer and shares that second), and adds `answer`: up to ten
cited rows (`path:line in method: excerpt`) with the question and scope. It answers only when
it is certain: coverage is complete, no gap file matched literally, the rows fit the hint,
and for callers the name is declared exactly once in the project, in the source a qualifier
names (`Policy` in `Policy.apply`, `module` in `module::fn`). Two questions, two names, a plain
word or anything less certain add no answer, and then no hint.

A search the model runs itself gets the same certainty without a turn. After a Grep-style
search tool with a literal pattern, or a shell command whose one `rg`, `grep`, `git grep` or
PowerShell `Select-String` looks for one literal identifier (word-bounded, optionally
qualified or followed by `(`), the after-tool hook adds that name's declaration and callers to
the tool result, under the same rules: declared exactly once, complete coverage, at most ten
rows. It refreshes Project Intelligence for at most 200 ms, so it answers from the index the
session warmed; a regex, several patterns, an inverted match or anything less certain adds
nothing.

The search is read from the command's words, never by running them. A wrapper whose options
Craft reads (`sudo`, `doas`, `env`, `VAR=value`, `time`, `nice`, `nohup`, `timeout`,
`command`, `exec`), Git's `-C` and a `bash -c`, `sh -c` or `pwsh -Command` script give the
same answer as the plain search; `git -C`, `env -C` and a `cd` in the script move where it
reads. A fixed-string search (`-F`, `Select-String -SimpleMatch`) reads its pattern
literally, so `\b` there is no word boundary. A wrapper that may run another program (`npx`,
`env -i`, `command -p`, a `PATH`, `GIT_*` or `RIPGREP_CONFIG_PATH` assignment), `xargs`, and a
pattern or program the shell builds at run time (`$NAME`) are not read. A host's PowerShell tool is read with
PowerShell quoting, so a Windows path keeps its backslashes; in Bash an unquoted backslash
before a letter makes the place unknown. A shell call the host runs in another folder
(OpenCode's `workdir`) reads from there. The answer is for the identifier exactly as written,
also after a search that ignores case (`-i`, or `Select-String` without `-CaseSensitive`).

A search that names files or folders (`rg -n apply lib`, `grep -n "fn text" src/catalog.rs`,
`cd lib && grep -n apply Few.java`) is answered for those places alone, and the answer's
`scopes` names them. Its callers are the ones there, and the name must still be declared
exactly once in the whole project. A search for a declaration (`rg "def run" tools/a.py`) of
a name the project declares more than once gets the declarations in those places. A name
nothing calls there gets its one declaration only when the declaration is there too. When
the places give no answer, the search gets the one for the whole project, so a search of a
file that does not hold the name still learns where the index has it. A place the shell
expands from a pattern (`lib/*.java`) is read as the folder before the pattern. More than 32
places, or a place a scope cannot spell, is read as the whole project. A search for a
declaration gets every declaration of the name, whether or not anything calls it.

A prompt also gets an answer, whatever intent it routes to (or with none), when it asks where a
dotted configuration key is set (`` Where is `compilerOptions.strict` set? ``: `--key`), which
documents mention one code name or file (`` Which docs mention `AdrSlug`? ``: `--mentions`),
or about decision records ("Which ADR decides…", "architecture decision record"): the index of
every record with its status, when there are at most 24. Records under a test or fixture
directory (`test`, `tests`, `__tests__`, `spec`, `fixtures`, `testdata`, `e2e`, or a name
ending in `-tests` or `-fixtures`) are test data: the answer leaves them out and says how
many. Same rule as above: complete coverage or nothing. `efficiency.lookup.enabled: false` turns all hook answers off.

### What a session's hooks may inject

Hook answers are bounded per answer, per hook and per session, so a long session does not pay
for the same text again and again.

- **Per hook.** One hook answer stays within 9,000 bytes on every host (`contextBytes` in
  `hosts/hooks.json`), because a context over a host's own cap reaches the model in part or not
  at all. What the bytes count depends on the host (`contextUnit`):

  | Host | The 9,000 bytes hold | The host's own cap |
  |---|---|---|
  | Claude Code | the context text, in UTF-8 | 10,000 characters per string; a longer one becomes a file path and a preview |
  | Codex | the context text, in UTF-8 | 2,500 tokens, which Codex 0.179.0 estimates as the text's UTF-8 bytes divided by four: 10,000 bytes; a longer one becomes a file path and a preview |
  | Copilot | the context text, in UTF-8 | 10 KB of tool-result context, all hooks together |
  | OpenCode | the context text, in UTF-8 | none documented; Craft's plugin hands over the text, not JSON |
  | Cursor, Gemini, Antigravity | the whole JSON answer, escapes included | none documented |

  The first three read the text out of the JSON answer before they measure it, so escapes do not
  count there. These are limits on size, not on tokens: they say nothing about how many tokens a
  model counts or what input is billed.

  A context that would pass the ceiling loses whole pieces, least
  important first (planning evidence and unfinished tasks of earlier sessions, the service
  map, open work plans, then hints), and ends with one line naming what was left out. The
  session identity, a resumed task and a test run that ran nothing are kept longest. Only a
  single piece larger than the ceiling is cut, with a marker.
- **Per session.** Hook answers from Project Intelligence stay within 16 KiB per context
  window, and an answer with the same text is given once per window: a search or question
  repeated forty times is answered the first time. A compaction starts a new window, because
  what was answered before it is no longer in the model's context. Past the budget the lookup
  does not run; the model's own search result stands, as it does without Craft.

The counts are kept in the session's `delivered.json` (under `routing.sessionRecords`; without
it there is no session budget and each answer is bounded only on its own) and shown by
`craft session`. Standards findings and test notices are not budgeted: they report what was
just written or run.

A recognized request establishes the session's intent, also on hosts that cannot show the
prompt hint. Edits are side effects of that intent: writing `ANSWER.md` after a lookup routes
nothing. Where the project declares standards, writing `PLAN.md` in a planning session routes
under `plan` with the file, as any edit in `story`, `explore` or `plan` work does, so its hint
names the standards covering the file, without the skills the prompt named. An edit routes `implement` only when no request established
another intent. Either is routed once per file until the next request, and only at one tool
hook: before the tool runs where the host shows context there, otherwise after it.

A shell command that names the project files it writes is an edit of them: an output
redirection (`>`, `>>`, `&>`, `2>`), `tee`, `sed -i`, `perl -i`, or the destination of `cp` and
`mv`. Those files get the edit's routing hint and, after the command, its anchor checks. The
command is read by its words, as the [safety policy](SECURITY.md) reads it: scripts,
interpreters, generators, formatters, variables, globs and relative paths after a `cd` are not
read, and the stop review checks what they wrote.

For requests that create, change or assess something, what they are about decides the
intent. Feedback and reading requests ("any feedback…", "look at the diff…") are reviews when
they name a change and otherwise follow the same table:

| About | Create ("write", "draft", "prepare") | Assess ("review", "compare", "what…") |
|---|---|---|
| Code or a change | `implement` | `review` (`plan` for compare/evaluate) |
| Spec, PRD, story, acceptance criteria | `story` | `story` |
| Tests, scenarios, coverage | `verify` | `verify` for questions, `review` for review |
| ADR, decision, options, trade-offs | `plan` | `plan` |
| Exploratory charter | `explore` | — |
| Report, message, notes, summary | no hint | no hint |

Identical hints are suppressed for up to 15 minutes (`routing.dedupeHints`); session start
and compaction reset this. Suppression never blocks work.

```sh
craft context-report --root examples/project --intent review --file services/orders/Order.java --budget-bytes 20000
```

`context-report` measures the selected guidance files: paths, hashes, bytes and estimated
tokens (`ceil(bytes / 4)`, a heuristic). The budget is report-only and never removes
guidance. It does not measure host context; see [sessions](SESSION.md#what-is-measured).
