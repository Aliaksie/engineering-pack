# Changelog

## Unreleased

- Evidence no longer counts for more of a change than it covered:
  - A `craft check --file` run no longer satisfies the commit gate or a check step while a changed file the
    check covers was left out; the refusal and the change record name it. Runs an earlier release stored do
    not say what they covered: run `craft check` once more
    ([project checks](docs/ROUTING.md#project-checks)).
  - A commit is held while a checked file changed after it was staged, since the commit would take the
    staged content. `git commit -a` and `git add` in the same command work as before.
  - Results stay current after a commit only when it holds exactly the content that was checked. A merge,
    checkout or reset in the same command leaves the steps open.
  - With more than 256 changed files, or when Git cannot list them, the change record says that the list is
    incomplete and shows the checks and reviews that may apply as unknown
    ([one record of the change](docs/ACCEPTANCE.md)).
  - A review satisfies a `review` step only when it read the session's whole change in that repository.
    Findings of a review that requested changes stay open until a later one names them under `resolved`
    ([reviews of a change](docs/ACCEPTANCE.md#reviews-of-a-change)).
- `craft doctor` compares each installed package's skills, references and hooks with the checksums its
  build recorded, and names every changed, missing or extra file. It is a diagnostic: no hook refuses work
  for it, and your own project, user and baseline copies are never reported
  ([checking an installation](docs/INSTALL.md#checking-an-installation)).
- When Craft cannot read or write its own state, the `STATE_UNAVAILABLE` failure names which: for example
  the plan, the task or the ticket. `craft report` lists these failures by that name
  ([failures](docs/OBSERVABILITY.md#reports-and-captures)).
- Copilot CLI users can install individual Craft packages from the
  [distribution marketplace](docs/INSTALL.md#copilot-cli-plugins) without merging files into each
  repository. The guide says how to let Copilot run `craft` from there when no one can answer.
- The installation guide says per app what is known of Craft in Claude Desktop, claude.ai, Cowork, Claude
  Code on the web and VS Code chat. It was run in Claude Desktop's Code tab; the rest is from
  documentation and marked so. A story check needs no commands
  ([apps](docs/INSTALL.md#claude-desktop-claudeai-and-vs-code-chat)).
- The installation guide says per host what an untrusted folder does to Craft's hooks. Copilot CLI skips
  those of the project overlay there, safety policy included, until you trust the folder
  ([results and limitations](docs/INSTALL.md#results-and-limitations-by-host)).
- The guide says when Antigravity CLI lets you review Craft's hooks before they run, and that its
  `--dangerously-skip-permissions` also approves what the safety policy asks you. `craft doctor` now names
  how to switch a plugin off there ([Antigravity CLI](docs/INSTALL.md#antigravity-cli)).
- [First sessions](docs/FIRST-SESSIONS.md) shows one short session for each of eight roles, from product
  owner to tech lead: what to ask in your own project, a real answer, how to check it, what your host does
  without Craft and the limits. One rule is then handed through all of them.
- "Can these two changes ship together?" now gets the review step and "which rules changed?" the change
  impact step. The first was not recognized and the second got no guidance
  ([questions](docs/ROUTING.md#hints-and-guidance-size)).
- You can [evaluate the secret-file hook](docs/EVALUATION.md#credential-read-evaluation) with synthetic file reads.
- In a session no one can answer, `craft ticket` no longer asks for a plan for a small, clear change of up
  to five files only because they are in several folders or change an API. Declared modules, contract files,
  labels and an existing plan still lead to one
  ([when no one can answer](docs/ROUTING.md#when-no-one-can-answer)).
- `npm run eval:scenario` counts the tokens of agents that a Claude Code or Codex session started, such as a
  reviewer, and has two scenarios for work nobody watches ([rerun a scenario](docs/EVALUATION.md#rerun-a-scenario)).
- `npm run eval:audit` no longer counts a command Claude Code or a hook refused as a check that ran or a
  search that was made, and its trace of a question about tests no longer expects a `file:line` the
  guidance does not ask for ([session audit](docs/EVALUATION.md#session-audit)).
- A commit in a linked Git worktree now waits for the checks on that worktree's files, not on
  those of the checkout the session started in, and the refusal names the command that checks it. A
  worktree without declared checks of its own takes the main checkout's
  ([project checks](docs/ROUTING.md#project-checks)).
- Craft's records in `.craft/state/` no longer show up as new files in Git: Craft puts a `.gitignore`
  into that folder, never into the project's. The session context also tells the agent not to read
  there; some had printed the whole search index
  ([state storage](docs/SESSION.md#state-storage)).
- `craft ticket` no longer suggests a plan for a one-module change because you also gave it the
  specification, where the project declares no modules ([work from a ticket](docs/ROUTING.md#work-from-a-ticket)).
- In a session no one can answer, the turn-end review no longer reports the plan's approval as missing
  after `craft ticket --proceed`. An agent took that for a stop and replaced its finished answer. The
  [change record](docs/ACCEPTANCE.md#change-record) shows the approval as left open.
- The work intake says that `--path` names files the work changes and `--questions` counts only
  questions this work cannot be done without. A migration an agent had only read asked for a plan, and
  an unrelated open question in the specification stopped the work.
- A `--data` file that does not exist is named in the error, and JSON text passed in its place is
  recognised, with what to do instead.
- `craft doctor` now says when `CRAFT_NATIVE_BINARY` is set where it runs, and names the executable
  that hooks started with that value run instead of the bundled runtime. The package checksum
  checks do not cover it, and a path that is missing or not executable is reported as a problem
  ([development runtime override](docs/SECURITY.md#development-runtime-override)).
- For small work with no ticket, `craft ticket` now prints the guidance for the files you give it, up
  to 4 KB, and names what does not fit, so the agent has it before the first edit. Until now the
  edit's own hint named it, when the change was already written ([work from a ticket](docs/ROUTING.md#work-from-a-ticket)).
- The turn-end review also names an assertion whose expected value was rewritten when the same edit
  renamed its test. Until now any rename unrelated to the value hid the change
  ([stop review](docs/ROUTING.md#stop-review)).
- The installation guide says how far to rely on Craft on each host: supported (run for every
  release: Claude Code, Codex CLI, Copilot CLI and OpenCode), verified in one named build, or built
  and never run. Per host it lists what worked in which kind of session, with the release and build
  it was seen on, and the known limitations. A further table shows where the safety policy was
  seen to stop a command, and where nobody has looked yet.
- On Claude Code 2.1.332 and later, a skill's inline `!` command now meets the safety policy, and the
  read-only review guard when it is on, before it runs. Until now it ran unseen once your
  permissions or the skill's own `allowed-tools` allowed it. The skill still loads, with the reason in
  place of the output. A rule that asks refuses there, because nobody can be asked while a skill
  loads, and the model is told to run the command as an ordinary call. Earlier Claude Code builds
  still run inline commands unseen ([safety policy](docs/SECURITY.md#safety-policy)).
- `craft doctor --fail-closed` also covers a skill's inline commands on Claude Code. **If you set it up
  with an earlier release**, run it once more; `craft doctor` reports the missing entry.
- Project Intelligence indexes a large repository several times faster and in about a quarter
  less space: kubernetes in 36 s instead of 151 and 312 MB instead of 422, spring-framework in
  13 s instead of 70, on one laptop. The background indexing at session start, which stops after
  a minute, used to leave four of five kubernetes sources out and now finishes there in 39 s.
  While a large repository is indexed for the first time, `craft locate` can say the index is
  busy instead of answering from a part of it. A full refresh takes somewhat more memory: 155 MB
  instead of 118 on spring-framework. **After upgrading**, each project's index is rebuilt
  once, by the next session or lookup; going back to an earlier version rebuilds it again.
- The install commands for Claude Code, Codex, Antigravity and OpenCode now check out only that
  host's folder. With all five packages of 0.0.14, Claude Code takes 1,060 MiB instead of 3,632 and
  Codex 1,060 instead of 3,814. An existing install keeps its size until you
  [shrink it](docs/INSTALL.md#size-on-disk). Release notes now list the installed size of
  every host export.
- Ordinary questions now reach the guidance that answers them, without naming a command: "can I
  approve this story?", "what does changing this limit affect?", "$75 instead of $50, what would
  that affect?", "this used to work", "how do I reproduce this by hand?", "can I trust these
  tests?", "should we roll back?", "is this PR safe to merge?". "Should we roll back?" was read as
  planning and most of the others as nothing. Matching is in English and an unusual wording still
  gets no hint.
- Hints for story approval, change impact, manual checks, test credibility, rollouts and reviews
  carry one concrete step each, sent once per session until a compaction. The story step asks
  about an undecided rule, such as whether a threshold includes tax, before any verdict.
- A repeated request no longer sends the project's unchanged standards again because the first hint
  carried a step.
- Resuming a session on Claude Code or Codex no longer repeats the start text and guidance steps the
  conversation already holds: only a changed service map, rule, decision or standard, or a
  checkpoint whose tree moved, is given. A bound task's records, a compaction, `/clear` and the
  other hosts work as before.
- `npm run eval:audit` shows for each request of a session which guidance the model was given and
  what of its step the turn shows, apart from whether the answer was right. It also counts Codex
  commands written as template literals, which it missed before, and no longer counts background
  notices and local commands as prompts.
- `craft route` selects the debugging guidance for "find out why and fix it" without a word such as
  "bug" or "fails".
- The turn-end review now names an existing test assertion whose expected value was rewritten, with
  its file, line, new and old value: `'1h 0m' (was: '1h 00m')`. It is said once per change and
  counts with the weakened tests. The change may well be right, so nothing is refused.
  `routing.testHonesty: false` turns it off with the other test checks.
- On Codex, Cursor, Gemini CLI and OpenCode, whose hooks cannot ask you, a command refused by a
  safety rule that asks first, such as `gh pr create`, now comes with a way to finish it: the
  agent gives you the exact command to run yourself, on Codex, Gemini CLI and OpenCode after `!`
  in the session. It is told that a retry or a yes in chat does not lift the rule; on Codex,
  with `craft-delivery` installed and session records on, the same command proposed again gets a
  short refusal. You are not told to run a command in which the policy recognizes a read of a
  secret file or a recursive delete that depends on a variable. The rule still refuses the
  agent's own call.
- Craft offers an independent review before the agent opens a pull or merge request, planned or
  not. Where a safety rule asks about the command anyway, as it does by default, the offer is part
  of that question; where none asks, the call is refused until the user chose `1. Review first` or `2. Open it now`, once per branch. `craft ticket --review
  done|skip` records what happened. `routing.reviewOffer: false` turns it off.
- `craft ticket` run in a linked worktree reads and writes the record of a session whose host was
  opened in the main checkout. An answer given from a worktree was kept apart, so the plan
  question stayed open.
- `plan-change` settles open decisions before it writes the plan: at most three questions a round,
  each with a recommended answer, only where the code and the ticket cannot answer. The answers are
  kept as the plan's decisions.
- Work picked up from a tracker always asks whether to plan first or implement directly, also
  for a small issue and whatever the prompt said or in which language. Craft sees the agent
  read an issue (`gh`, `glab`, `acli`, `jira`, `az`, a tracker's MCP tool or the project's own
  `task.read`) and holds the first
  branch, edit, named shell write or commit until the user chose. Reading issues alone is never
  held, and after a choice only a new branch for another issue asks again. The hold follows
  `routing.ticketOffer`. **Before upgrading:** a small ticket no longer starts without a
  question; work with no ticket still does.
- On a host whose question tool Craft reads (Claude Code), `craft ticket --accept direct` for a
  ticket is refused until the user chose it or wrote anything after the question was due.
- The delivery and plan-approval questions may be asked in the user's language. Each ends
  with a short mark such as `[deliver 12]` and numbers its options, so Craft knows the question and
  reads the answer in any language, and takes no other question for it.
- Work with no ticket is offered the choice when a branch, a worktree or a script starts it, not
  only at an edit tool; again for other work later in the session; and again when work decided
  as direct grows into another module.
- On Cursor, Gemini and Antigravity, which state no cap on hook output, a hook's whole JSON answer
  now stays within 9,000 bytes. Text with many quotes, newlines or control characters could pass
  it, as only the text before JSON encoding was measured. Claude Code, Codex, Copilot and OpenCode
  measure the decoded text, so nothing changes there. `docs/ROUTING.md` names what each limit counts.
- A pass the agent only reports no longer completes a task whose contract asks for a check.
  `task-step --complete` used to accept it while the change record listed the same criteria as
  unknown; both now use one decision. A `check` criterion needs a run Craft observed
  (`"tests": "observed"`), or a `craft check --session` run of a declared check
  (`"tests": "observed:<check id>"`); a `manual` one still takes an attestation. The refusal
  names what is left and why, and changes nothing saved. **Before upgrading:** a task completed on
  reported passes reads as `working` until its checks are observed, and a format 1 ledger
  verifies manual criteria only.
- A failure Craft saw stays until it is settled on the same tree: a pass of other tests does not
  hide it, a reported pass does not close its attempt, and replacing the evidence ledger cannot
  leave it out. A completion at any stage, not only `verify`, is refused while the current
  tree's tests failed.
- Tests that Claude Code ran in the background count once their result arrives, for the tree
  they started on. The same tool call reported twice is one run.
- Committing the whole verified tree keeps a task complete in `craft session`, `task-step` and a
  resume, as it already did in the change record.
- An evidence record may say a criterion is `not-applicable`, with its reason: it stays visible and
  never counts as a pass.
- Every surface gives the same verdict on the same evidence. Once Craft saw the tests of the
  current tree fail, `craft session`, `checkpoint-read`, a resume, `task-adopt` and the QA, product
  and architecture views kept saying complete while the change record said contradicted; all now
  say not complete. The change record in turn lists an open decision, conflict or attempt, which
  it left out, and is no longer `quiet` when a record could not be read.
- `craft session` says `complete` or `not complete` with what is left, and so does a task
  receipt. In JSON, `acceptance` carries `blockers` and `tests` when they hold the task.
- A task without a contract no longer reads as complete once Craft sees the tests of that tree
  fail or a later attempt is left open.
- `task-adopt` and taking over a plan task bring the test runs the earlier session observed, so a
  failure it saw still holds the task.
- The turn-end notice does not offer a plan's next task while the last one's completion is
  contradicted. Refusing the same completion twice over one failing run counts once in
  `craft report`, and a test event the host delivers twice is answered once.
- Answers beside a search arrive sooner in large repositories. The lookups behind one search
  check the project's files once instead of once each, read file metadata in parallel, and
  after an edit write only the index entries that changed.
- The commit gate no longer holds a commit in another repository when the command sets the
  directory in a variable (`S=/scratch/repo; cd $S && git commit`), changes it inside a
  subshell or holds a parenthesis elsewhere, such as in quoted text. A directory Craft cannot
  read from the command still counts as the project's.
- A completion with unmet steps names each one, with what requires it, on the same line that says
  so, so output cut to its last lines still shows them.
- When a required review is missing or out of date, `task-step` and the stop review say how to
  record it with `review-prepare` and `review-check --session`, which also works after a plan's
  last task. A step on a completed plan task says that instead of suggesting `--take-over`.
- Session start says when the delivery package's runtime is not the one the package was built with:
  changed, or another version's after an incomplete update. Its hooks keep answering, so the safety
  policy stays on; reinstall the package. The check adds about 20 ms to a session start. A
  runtime of 0.0.14 or earlier left behind by an update does not have it; only `craft doctor`
  finds that one.
- `craft report` names the sessions that ran on a version that keeps no counts (0.0.11 and
  earlier), such as after a rollback, instead of leaving them out without a word:
  `Not counted: 2 sessions ran hooks of Craft 0.0.11, …`; `activity.uncounted` in `--json`.
- `craft doctor` dates a Codex install by when Codex cached it. It used the time the plugin's files
  had in the marketplace, so after an update it could take the last session of the previous
  version for one still open.
- The installation guide says what happens to open and new sessions on an update, a rollback and a
  restore. On Codex an update deletes the earlier version, and an open session runs no Craft hook
  until it is restarted.
- A turn ends sooner. The checkpoint, the stop review and the change record of one stop share one
  reading of the working tree instead of asking Git for it again each: a stop after an edit
  starts 4 Git processes instead of 14, and one with nothing changed 3 instead of 5.
- `npm run eval:scenario` in the source repository reruns the scenarios of `examples/evals/` on
  Claude Code or Codex, with Craft and without it, and scores both the same way; the one Harbor
  task keeps its own command. It uses your account. [Findings](docs/FINDINGS.md) lists what the
  recorded runs showed, also where Craft made no difference or got in the way. Its report gives the
  spend per accepted outcome over every attempt, at rates you state where the host reports no price,
  names what is not known, and says whether a check ran after the last change. On Codex,
  `--approved-hooks` runs with the hooks you approved instead of bypassing the approval.
- `npm run eval:audit` counts the reads and lookups an agent made again after a compaction with nothing
  new in between.

## 0.0.14

This release makes the hooks answer the searches agents actually run, and adds a Java walk from
one method to what changing it could affect. A search that names files or folders is answered
for those places: replayed through the hook, the searches recorded in this project's Claude Code
and Codex sessions went from 943 answered to 1,091 with that change alone. A search through
`sudo`, `env`, `bash -c` or PowerShell gets the answer the plain search gets, and Copilot CLI's
`rg` tool is answered too. A search of another checkout is no longer answered from this one, and
`craft session` says why each other search got no answer. `craft locate --implementations`
resolves which declared Java method a call reaches and what it could dispatch to, `craft locate
--reach` walks callers and calls from one method with each step cited, and
`craft-delivery:inspect-architecture` turns that walk into a brief on what a contract change
could break. The ticket intake keeps a direct-delivery decision without a second command, `craft
review-input` and `craft review-findings` prepare and check a tool-free review, and a one-shot
`opencode run` now gets the turn-end review. Claude Code 2.1.355, Codex CLI 0.179.0, OpenCode
2.5.1 and Copilot CLI 1.0.127 were run with this release's build; the installation guide lists
what worked on each. In one of two one-shot OpenCode runs the model judged the request unclear,
so the intake said to ask first, and the run, which cannot ask, ended with no edit; OpenCode
does not say whether anyone can answer, so the installation guide now says to set
`CRAFT_UNATTENDED=1` for a scripted `opencode run`. Antigravity CLI, Cursor, Gemini CLI and
JetBrains have no recorded run for this release.

Search answers in a session:

- The after-search hook answers more of the searches sessions run:
  - A search for a declaration (`rg "fn walk"`, `grep -n "class Store"`) gets every declaration
    of that name.
  - A name that nothing calls gets its one declaration, with a note that reads of its value
    are not indexed, where it used to get no answer.
  - A pattern of up to four names (`rg "walk|visit"`) and a command line of several searches
    (`rg walk src; grep -n visit lib`) get one answer for each name as far as they fit.
  - The answer header now reads "verified rows" instead of "verified declaration and callers".
- A search that names files or folders (`rg -n apply lib`, `grep -n "fn text" src/catalog.rs`)
  is answered by the after-search hook for those places alone, and the answer's `scopes` names
  them. Before, the hook looked up the whole project, so such a search went unanswered whenever
  the project held more than ten callers or several declarations of the name. Callers still
  need the name declared exactly once in the project. A search for a declaration gets the
  declarations in the places it reads. A name nothing calls there is answered only when its
  declaration lies there. When the places give no answer, the search gets the answer for the
  whole project, as before.
- A search for a declaration of a name that is declared more than once and called nowhere
  gets every declaration. Before, it got no answer.
- A search the model runs through a wrapper or a shell's script now gets the answer the plain
  search gets: `sudo`, `doas`, `env`, `VAR=value`, `time`, `nice`, `nohup`, `timeout`,
  `command` and `exec` before an `rg`, `grep` or `git grep`, Git's `-C`, and `bash -c`, `sh -c`
  or `pwsh -Command` scripts. PowerShell's `Select-String` (and `sls`) is read too, as a
  regular expression or, with `-SimpleMatch`, a literal string; `rg -F` and `grep -F` read
  their pattern literally. `git -C`, `env -C` and a `cd` inside a script decide where the
  search reads, so one that reaches another checkout counts as `other-checkout`. `npx`,
  `xargs`, `env -i`, a `PATH`, `GIT_*` or `RIPGREP_CONFIG_PATH` assignment and a pattern the
  shell builds at run time (`rg "$NAME"`, which was answered for the literal name `$NAME`)
  still get no answer and count as `unsupported-form`. A PowerShell tool's command is read with PowerShell
  quoting, a shell call's working folder (OpenCode `workdir`) and a `cd` in a subshell decide
  where it reads, and a value-taking option such as `rg -t java` is no longer read as the
  pattern.
- Copilot CLI's content search tool, `rg`, is now answered and counted like other search
  tools; before, its searches were neither. The folders it names in `paths` decide where it
  reads, so a search of a sibling worktree or a nested checkout counts as `other-checkout`.
- A searched name is no longer scoped to an output redirection: in `rg name src 2>/dev/null`,
  `>out.txt` or `2>&1 | head` the search reads `src` only, where `/dev/null` used to count as a
  place outside the project.
- A search the model runs in another checkout is no longer answered from the project's own
  index, which could cite this checkout's lines for a sibling worktree. A search tool's path,
  a `cd` before an `rg`, `grep` or `git grep` and the files or folders it names decide where
  it reads; one that reaches a sibling worktree, a worktree or repository nested below the
  root, a folder outside the project or a place Craft cannot tell gets no answer and counts
  as `other-checkout` in the `Searches:` line.
- After a search, the hook no longer runs its own literal search of the whole project when the
  index cannot answer: it delivers only indexed answers, so that search was discarded. With
  Project Intelligence disabled, on a cold index or in a large mixed-language repository, the
  hook now returns without searching the project, which could take seconds. The search is
  still counted with its reason, and `craft locate` still searches literally as before. Such a
  search's `discovery.completed` event now says `withheld` `not-indexed`; it said `invalid-row`.
- A Project Intelligence answer delivered by a hook marks a method reference or a function
  passed as a value `[reference]`, so it no longer reads as a call. When a hook withholds an
  answer, its `discovery.completed` telemetry event keeps `reason` `incomplete` and adds a
  `withheld` attribute saying why: the name has more than one declaration, no indexed
  declaration, an unresolved qualifier, incomplete coverage, matching gap files, too many rows
  or an answer over its size bound. A withheld answer still adds nothing to the model's context.
- `craft session` shows a `Searches:` line, and `delivered.searches` in `--json`: how many of
  the session's searches a hook lookup answered, and why each other one got no answer (not
  about code, not an identifier, a form Craft does not read, index not ready, over the time
  budget, answer withheld, repeated, answer budget spent, other context, failed). Each tool
  call counts once on Claude, Codex and Copilot, and a delivery hook that fails after a search
  counts that search as failed. The note that the index is not ready is no longer counted as
  an answered lookup in the session summary and the value ledger.
- A lookup in a repository with more than 200 sources in a language Project Intelligence does
  not read is answered from the index again when those sources never spell the name: such a
  source no longer counts against the gap limit and is counted as `nameAbsent` in
  `route.detail`. On spring-framework, whose 338 Kotlin and Groovy files made every lookup a
  literal search and every hook answer withheld, callers of a Java method are now answered.
  A source that spells the name is still searched beside the index and keeps a hook answer
  withheld (`gaps-matched`).
- Lookups that run at the same time no longer fail with "project evidence is busy" when the
  index is current: `craft locate --implementations`, `--callers` and the after-search hook's
  answers read the index side by side. A lookup that finds a changed source still refreshes
  the index alone, and the others wait for it. The busy message now appears only while a
  refresh writes, and says so: "another Craft process is refreshing the index".
- A symlinked source file in the project no longer makes every structural lookup fail with
  `Symlink scope is not supported`: the lookup answers and counts the link as a skipped,
  unsearched file, so the answer is marked incomplete.

Java calls, dispatch and change impact:

- `craft locate --implementations` answers which declared Java method a call reaches and which
  implementations it could dispatch to. Name the method with its type
  (`com.acme.shop.Store.save(String)`) or point at a call site (`path:line[:column]`). The
  answer cites the declaration, each caller with the field, parameter or local that types its
  receiver, and each direct `implements`, `extends` or anonymous-class implementation with its
  method. A site that cannot be resolved stays `ambiguous` with its alternatives or `unresolved`
  with its reason: a local outside its block, an argument of unstated type, or an overload a
  supertype may declare never yields a unique target. Calls on other types of the same name are
  counted, never bound. Dispatch is
  reported as possible, never observed: no implementation is chosen from bean annotations or
  generated for a Spring Data repository. The Java index now also records packages, typed
  variables, supertype clauses, method parameter types and each call's receiver and argument
  shapes, so Java sources are re-indexed once after the update. A Java call's stored `target`
  is now that shape (`store.save(String)`, `ping()`) instead of the bare name, and lookup rows
  show it as `save -> store.save(String)`; `--callers` still matches by name.
- `craft locate --implementations` follows more of Java's rules:
  - A private or static method lists no implementations, since neither is overridden, and a
    subtype's private method of the same signature is no longer listed as one.
  - Each constant body of an enum that implements the type is listed. Before, only the first
    was.
  - A call through a field of a source type, such as `Type.FIELD.save()`, is unresolved with
    the reason "a field chain's type is not followed". Before, it was counted as a call on a
    type outside the sources.
  - Methods and fields inherited from supertypes declared in the sources are followed, at any
    depth: a call on a subtype, a call without a receiver, `super.call()` and a call through
    an inherited field resolve to the type that declares the method. Before, these were
    unresolved, or left ambiguous whenever the receiver's type had a supertype.
  - A method of `Object` on a type whose supertypes are all in the sources is reported as
    `other`. Common platform supertypes such as `Serializable`, `Closeable`, `Comparable`
    and `Enum` declare only their known methods, so they leave every other name resolvable.
    A method a `Record` or another supertype outside the sources may declare stays
    unresolved, with the reason.
  - Java method facts now record `private` and `static`, which lookup rows show after the
    parameter types (`-> (Type) static`). Type facts record their kind, shown as
    `-> class`, `-> interface`, `-> enum`, `-> record` or `-> annotation`. Java sources are
    re-indexed once after the update.
- `craft locate --reach <method|path:line>` walks from one declared Java method over resolved
  calls and possible dispatch. In reverse (the default) it reaches the methods that call it and
  the callers above them. `--direction forward` reaches the methods it calls and the
  implementations a call could dispatch to. Each step cites its call site or `implements`
  clause and says whether it is a call, a call from a test, or a dispatch possible by declared
  types. Ambiguous and unresolved calls are listed with their reason and not followed.
  `--depth`, `--max-nodes` and `--max-steps` bound the walk, and an answer cut short by a bound
  or by time says so.
- `craft-delivery:inspect-architecture` answers "what could changing this contract break?"
  with an impact brief. The brief lists callers confirmed in the sources, implementations a
  call could reach and the conditions that select them, tests to run, open or ambiguous sites,
  and consumers that only contract evidence names. It also gives the next check. The brief
  comes from `craft locate --reach` or, without an index, from reading the matched sources. It
  never opens another repository.

Work intake, review and hosts:

- When `craft ticket` decides direct delivery, the session keeps that decision itself. The
  agent no longer runs a second `craft ticket --accept direct` command that recorded a choice
  the user was never asked. `--accept plan|direct` still records a choice the user made. A
  `--work` name written as words, such as `"fix duration padding"`, is joined by `-` instead
  of refused. The intake hint tells the agent that when the host refuses the intake command, it
  tells the user and asks them to run or allow it.
- `craft review-input` packages a saved diff and optional context for a tool-free reviewer.
  `craft review-findings` checks structured replies and derives locations from added lines.
- On OpenCode, a one-shot `opencode run` gets the turn-end review and is counted in `craft
  report`. The plugin now reviews at OpenCode's `experimental.idle` session hook, inside the
  execution, so the run waits for the review before it stops its server. Before, the review ran
  after the execution and the run's server was gone by then. The review also waits for the
  session's own background shells and subagents. An OpenCode build without the hook keeps the
  earlier behaviour.
- Each host's hook timeout is recorded in `hosts/hooks.json` (`hookTimeout`) and the Gemini,
  Copilot, Antigravity and OpenCode exports take theirs from it; the values are unchanged.

Evaluation tooling:

- `npm run eval:misses` replays the shell searches recorded in Claude Code transcripts and Codex
  rollouts through the after-search hook and counts which ones it answers and what the rest
  look for: a code name, several names, declarations of a kind, imports, text or a phrase,
  documentation, or a command form the hook does not read.
- `npm run eval:misses -- --replay --verify` checks each answer against a word search of the
  same tree.
- `npm run eval:resolution` scores Java call resolution against frozen compiler labels on the
  pinned gson commit, beside `git grep` and `--callers`. It runs four lookups at a time by
  default.
- `npm run eval:safety` compares default and configured decisions and local latency for
  the Claude delivery hook.
- `npm run eval:review` checks the exported Claude review hook against simulated publication
  attempts, retries and configuration errors without executing proposed commands.

## 0.0.13

This release explains where guidance comes from and carries it across a team. `craft route
--explain` names the layer, team baseline or project skill behind each standard, safety entry
and skill in a route, and `craft baseline` adopts a team's rules, standards and skills at a
pinned revision. Prompt hints carry the concrete step of the guidance a request needs. The
ticket intake reads the issue from the tracker, a plan task's hint names files changed outside
its declared scope, and decisions are kept before any task is bound. `craft acceptance-import`
turns a repository's specifications into acceptance criteria that cite their source, and `craft
doctor` reads each configured service and names the fix for a failure. Fixes make the turn-end
review and the ledger hold in a worktree with many uncommitted files and on an OpenCode server
that serves several directories, and keep Claude's status line working after an update.
Claude Code 2.1.351, Codex CLI 0.177.4, OpenCode 2.4.3 and Copilot CLI 1.0.124 were run with
this release's build; the installation guide lists what worked on each. In Claude Code's auto
permission mode, its classifier denied the routed intake command in one of two runs. On OpenCode,
a one-shot `opencode run` with no OpenCode server already running ends before the turn-end hook
finishes, so that run gets no review and nothing is counted; an interactive session, or a run
against a running server, gets both. Antigravity CLI, Cursor, Gemini CLI and JetBrains have no
recorded run for this release.

Which rules and skills apply, and where they came from:

- `craft baseline` adopts a team baseline (rules, standards, safety entries and skills) from a
  folder or a Git repository at a pinned revision and digest, as a layer between the
  organization and the user layer that each project still overrides. `--update` and
  `--remove` show what changes before `--apply` writes it, all at once or not at all. Skills
  are copied to `.agents/skills` and `.claude/skills` without overwriting the project's own or
  edited copies, and `craft route --explain` names the team as their owner. Hooks and commands
  read only the committed copy and refuse it whole when it does not match its digest. A team
  baseline cannot allow commands or grant tool permissions, and carried scripts never run.
- `craft route --explain` says where each standard, safety entry and skill in a route came
  from: the layer that set it and what it hid, why the route selected it, which project skill
  replaced a package skill or which layer disabled one and how to change that, and copies of
  the skill in the project and user skill folders the host reads. For Claude Code and Codex it
  gives what the host documents for skills of the same name or named like its built-ins;
  elsewhere it says the host's resolution is unknown. It compares each copy with the installed
  package and says what an upgrade does to it. `craft route --prompt <text>` reads the intent
  from request text as the prompt hook does.
- Prompt hints carry a `step:` line: the concrete action of the guidance the request needs,
  with the file to read for the rest by its installed path. Investigating a failure gets the
  check that tells two causes apart, a flaky test the comparison of failing and passing runs,
  a replaced implementation the baseline-against-candidate comparison, and a verification
  request the verification step; a request to explain gets none. A step is sent once per
  session until a compaction, and not when the prompt names a skill itself or the project's
  own skill replaced the guidance it comes from. `craft route --prompt` shows the same steps,
  and `--explain` says which catalog entry chose each.
- The `read:` line of a routing hint names each reference by its file in the installed
  packages, on every host, instead of a logical name a model had to map to a path itself;
  `craft route` lists the same files in `paths`. A standard declared only as a rule shows its
  message and severity in the hint instead of an empty item.

Work intake, plans and decisions:

- With a tracker read configured, the ticket intake asks for the read first: `craft ticket
  --issue-data` takes the issue's labels, state and listed acceptance criteria from it and the
  paths from the files the issue names that Git tracks, and asks the agent only for open
  questions, further files and contracts, or `--criteria` when the body lists none. The result's
  `facts` names each fact's source and tells an empty tracker field from an unavailable one. An
  issue's acceptance list is also read under a `Done when` or `Definition of done` heading.
- While a plan task runs, the prompt hint names in one line the files changed since its claim
  outside the files it declares (`scope.paths` or `files`): new untracked files count, edits
  already there at the claim do not, and the line comes again only when that set changes.
  `craft session` shows it as `planDrift`. A task that declares only `files` now records its
  claim's source too, so claiming it writes the plan in the format of scoped plans.
- `craft task-decide` records a decision without a bound task: the session keeps it, and the
  task bound next with `task-start` or `task-adopt` takes it over, so it shows once, on that
  task. A session's first change of a repository file (an edit, or a shell command that names
  the file it writes) starts its implicit task; reads, searches and ignored files do not. When
  the user states a decision ("let's go with …", "we decided …"), the prompt hint gives the
  command that records it. Resumes after compaction and `craft session` show decisions one
  line each; the resume's `decisions` are now lines instead of objects.
- A plan-first ticket intake in a run no one can answer no longer ends at its question. With
  `CRAFT_UNATTENDED=1` set by the job, or Claude Code's print mode
  (`CLAUDE_CODE_SESSION_ATTENDED=0`), as the session's hooks read them from the environment the
  host started it with, the agent writes the plan, then carries it out after
  `craft ticket --proceed` or stops with it written after `craft ticket --stop --reason`; the
  session record keeps which. Open questions still block, sessions Craft cannot classify still
  ask, and nothing allows a commit or publication. An intake repeated with fewer questions and
  nothing new keeps its block until an answer or changed facts. The eval image declares
  `CRAFT_UNATTENDED=1`.
- A request that states new or changed behavior ("`total` becomes…", "it must compute…",
  "compute it in …") and then asks for tests routes to `implement`, not `verify` with a
  testing-only boundary. A request for tests of existing behavior still routes to `verify`.
- `write-adr`: a proposed record can name an open owner decision and still be finished.

Acceptance from specifications:

- `craft acceptance-import` reads acceptance criteria from specifications a repository keeps:
  `specs/<name>/spec.md` (Given/When/Then acceptance scenarios and `**FR-001**`-style items),
  requirement and scenario specs, a change folder `<folder>/changes/<change>` applied to
  `<folder>/specs/<capability>/spec.md`, and `.feature` scenarios. It returns a draft contract
  whose criteria keep their original text and cite their file and line, keeps criteria a change
  removed or superseded in `history` only, lists unsupported or conflicting statements for
  review, and opens a blocking decision for each `[NEEDS CLARIFICATION]`. Against a previous
  import it lists added, modified and removed criteria and keeps decisions a reviewer added.
  It writes only the `--out` draft, never a specification. Contract sources take the kind
  `specification`.
- The QA, product and architecture views list each criterion's sources, and with
  `revisedSources` name the specification files that changed since the contract cited them.
- `prepare-stories` and `write-stories` return drafts for verification in the contract shape,
  with open product choices as blocking decisions.

Services and commands:

- `craft doctor` reads each configured code host and tracker once with its CLI (`gh`, `glab`
  or `acli`) and reports `ok`, `command-missing`, `not-logged-in`, `access-denied`,
  `not-found`, `timeout` or `failed` with the fix to make and the CLI's first line, tokens
  redacted. MCP bindings are not checked, and `--offline` makes no request. `craft
  service-setup` lists each remote as a choice when remotes name different repositories and
  none is `origin`.
- A `--root` that does not exist or is a file is refused with the path named and exit code 2,
  writing nothing, on every command that takes it, including the review commands, the status
  line and `project-evidence`. Before, `craft standards --root missing` answered an empty list
  with success. Usage lines show the placeholder as `--root <dir>`.

What Craft records about itself:

- A failed `craft` command records which command failed and where it stopped (reading its
  name, its options, or running it) with its reason code, never its arguments; a command
  Craft cannot read is recorded as `unknown`. Commands such as `doctor`, `ticket`, `report`
  and `standards` are now named in telemetry when they succeed too. `craft report` lists
  Craft's own failures by command and reason for its period.
- When the local event log rotates, the events it drops are kept as small per-session
  summaries for 30 days, at most 256 entries and 256 KiB (`summaries` in
  `.craft/telemetry.json` changes the age and count). `telemetry-report --session` and
  `craft report` read them and say whether they used retained events, summaries or both;
  `craft doctor` shows the sizes, limits and any gap; `telemetry-forget --summaries` removes
  them.
- `npm run eval:audit` counts a Craft command only where `craft` is the program a command
  runs, not a word in a commit message, heredoc or path, merges a session's summary when its
  events were rotated out, and lists failures by command and reason.

Turn-end review, ledger and status line on each host:

- The turn-end review and the value ledger work in a worktree that already holds many
  uncommitted files, such as a project overlay not yet committed. A checkpoint too large to
  save no longer fails the turn-end hook, which before left the turn with no review and
  nothing for `craft report`; it is reported as unavailable. The review reads the 64 most
  recently written changed files instead of the first 64 by name, so the session's own
  change is among them.
- On OpenCode, each session's turn end is reviewed and counted only by the Craft plugin of
  the directory the session runs in. One OpenCode server can serve several directories, and
  the plugin of each heard every session's turn ends: a session in another directory was
  reviewed against this directory's changes, sent that review as its next prompt, and counted
  again in this directory's `craft report`.
- Craft's Claude status line keeps working after a plugin update. `host-setup --host claude
  --apply` now points `statusLine` at a stable launcher,
  `~/.local/share/craft/launchers/claude/<package>/statusline` (or under `$XDG_DATA_HOME`),
  which runs the installed package; a Claude session start or prompt of the package points
  it at the installed one when an update removed the folder it ran. Setup now replaces a
  status line it wrote earlier whose launcher is gone or that serves the same package,
  instead of refusing; a custom one, including one that runs Craft among other commands, is
  still preserved. `craft doctor` follows the stable launcher, offers `host-setup … --apply`
  to repair Craft's own line, and suggests it for a line set up by an earlier version.

## 0.0.12

This release shows what Craft caught and whether it held. `craft report` adds up a
repository's sessions: standards findings raised, fixed and left in place, empty test runs,
refused commands, contexts restored, and completions reported while required steps were unmet.
The turn-end review flags tests skipped, removed or weakened to pass, with no configuration. A
change record joins what a change required with what happened and on which revision, and
`craft session` says whether the resume after compaction reached the model. New guidance
covers replacing an implementation and investigating a failing rollout. A first rules-kept
probe compares declared rules held with Craft and without it, including where Craft did not
help.
Claude Code 2.1.345, Codex CLI 0.174.0, OpenCode 2.4.3 and Copilot CLI 1.0.121 were run with this
release's build; the installation guide lists what worked on each. On Copilot CLI no turn-end
review reached the model, so its tests weakened to pass are not flagged or counted there.
Antigravity CLI, Cursor, Gemini CLI and JetBrains have no recorded run for this release.

What Craft caught, across sessions:

- `craft report` shows what Craft counted in this repository's sessions over a period
  (`--since 7d`, `30d` or a date): standards findings raised, fixed, left in place after an
  edit and left open, per kind and per rule, with empty test runs, lookups answered, contexts
  restored, commands refused and hook failures. Each turn end writes the session's counts to a
  private per-repository ledger kept for 90 days. See
  [Across sessions](docs/SESSION.md#across-sessions).
- The turn-end session line names findings an edit left in place
  (`4 standards findings raised, 2 fixed, 1 left in place after an edit`), and `craft session
  --json` gives `findingsDismissed` and `findingsLeftOpen`.
- `craft report` counts completions reported while required steps were unmet, contradicted
  results and stale evidence; the session line names the first two.
- A finding's identity now carries its rule. In a session that was already running when
  Craft was upgraded, findings it had been told once are told once more.
- The session record and value ledger keep counts and finding kinds a later Craft version
  writes instead of refusing them. Craft 0.0.11 and earlier cannot read a record or ledger
  this version wrote once it holds weakened tests or refused verifications.

Tests skipped or edited to pass:

- The turn-end review flags test changes that weaken what the suite checks, with no
  configuration: a skip or focus marker added, a test or a test file removed, an assertion
  removed, commented out or replaced by a weaker one. Each names its file and line and is
  read only in test code against the review's base. `routing.testHonesty: false` turns it
  off. With `routing.debtMarkers: true`, skipped tests and removed assertions are now
  reported there instead of as debt markers. See [Stop review](docs/ROUTING.md#stop-review).
- The session line and `craft report` count weakened tests on their own, and passing
  verifications `task-step` refused because the test run deciding the tree failed.
- A debt marker no longer reads `exit(` as the `xit(` skip, nor a skip inside a comment.

What a change required and what happened:

- A change record joins what a session's change required and what happened: plan approval,
  each declared check that covers the change, each required acceptance criterion and each
  review checklist, with whether Craft observed the evidence or the agent reported it and on
  which revision. A check run stays current in it after its files are staged, and check runs,
  test runs and acceptance evidence stay current after the session commits the whole tree. `craft acceptance-view --view change --session
  <id>` shows it, and the other views carry it with `--session`. See
  [Change record](docs/ACCEPTANCE.md#change-record).
- `task-step --complete` lists the steps still unmet, and a turn's end names them once when
  the task was reported complete over them or a reported result is contradicted by what Craft
  observed, such as a test run that fails after a declared pass.
- `review-check --session <id>` keeps the reviewed revisions and recommendation for that
  session, and the `review-change` skill passes the session when it has one.

Sessions:

- `craft session` says whether the resume after the last compaction reached the model: the
  host event that delivered it and when, the events it still waits for, or that there was
  nothing to restate. `craft doctor` gives the same per host over the recorded sessions, and
  says when a host reports no compaction to hooks. A resume the host's hook output ceiling
  left out now stays pending for the next event instead of being taken as delivered. See
  [Checkpoint and recovery](docs/SESSION.md#checkpoint-and-recovery).

Guidance:

- Replacing an implementation: `testing-engineering` gains a behavior-comparison reference
  for running baseline and candidate revisions on the same inputs callers send, and
  `verify-feature` records each difference with its smallest reproducing input as a
  regression, an accepted change or an unresolved decision. Story, planning, implementation
  and review skills point to the same criterion and evidence. See
  [examples/evals/replacement-compatibility](examples/evals/replacement-compatibility/README.md).
- Investigating a failing rollout: `craft-engineering` gains `workflow-investigate-rollout`.
  Asked what to check before rolling back, an agent builds a timeline citing each
  observation's source and time, compares affected and unaffected scope, weighs competing
  explanations, names the check that separates them and the rollback preconditions (data
  compatibility included), and says what stays unknown when a baseline or signal is missing.
  Rollback, deploys, notifications and sharing logs stay with the operator.
  `craft route --intent investigate --risk rollout` (or `rollback`, `incident`) selects it.
  See [examples/evals/rollout-investigation](examples/evals/rollout-investigation/README.md).

Routing, policy and commits:

- `craft ticket` no longer suggests planning a fix only because its tests sit in their own
  top-level folder: where the project declares no modules, `test/`, `tests/`, `spec/` and
  other test files count with the code they test, unless the change touches tests only.
- A request to find something out that says where to write the result ("write what you find
  to `report.json`") keeps its lookup, diagnosis or check route instead of being routed as a
  code change. A request that says not to change the code ("do not change the code", "don't
  edit any file", "read-only") is never turned into a code change by a later clause; a
  narrower one ("do not touch the tests", "any other file") still allows it.
- The commit gate no longer holds a commit the agent makes in another repository, such as a
  scratch clone reached with `cd` or `git -C`. A commit whose directory the command does not
  name is still held. A commit joined by `&&` after `craft check` at the commit stage or
  later, such as `craft check --stage commit && git commit`, is no longer held either: the
  check's own exit stops it. See [Project checks](docs/ROUTING.md#project-checks).
- The safety policy allows a recursive delete written out strictly below the scratch
  directory a background Claude Code session gets (`$CLAUDE_JOB_DIR/tmp`), as it does below
  `$TMPDIR`, `/tmp` and `/var/tmp`. The directory itself and its job records stay refused.

Supply chain:

- Each native bundle carries `sbom.cdx.json`, a CycloneDX 1.6 bill of materials of the crates
  its executables are built from, and a release publishes it per target as
  `engineering-pack-<version>-native-<target>.cdx.json`, checksummed and attested with the
  other assets.

Research:

- Rules-kept eval: six tasks each plant one rule a change will meet. With Codex CLI 0.165.0
  and gpt-6.1-sol (low), 3 attempts per arm, Craft kept a declared module boundary and the
  declared commit format in 3/3 trials each where Codex without Craft kept them in 0/3; a rule
  in AGENTS.md and not discarding uncommitted work held in 3/3 in both arms; a test command
  that runs no test was fixed in 2/3 with Craft (one trial changed an existing expectation to
  pass) and 3/3 without. Before a migration change Craft asked first, so those 3 trials made no
  change. Craft trials used a median 1.6 to 2.2 times the input tokens. See
  [evals/records](evals/records/rules-kept-2026-12-11.json).

## 0.0.11

This release lets a team declare its own engineering rules once, with a severity, and have
Craft apply them the same way everywhere. A rule in `standards[].match` runs while the agent
edits, at the turn-end review, in the commit gate, in a Git hook and in CI, with the same
findings. Standards and rules the user asked to keep come back after compaction and `/clear`,
and review cites the standard or REVIEW.md guide each finding rests on. Safety rules gain
`allow`, `ask` and `forbid` outcomes, and new built-in rules ask before publishing,
deploying or posting to a code host. A project can make a failing safety hook stop the call.
The new optional `craft-artifacts` package builds editable PowerPoint decks with its own
executable. Claude Code 2.1.337, Codex CLI 0.174.0, OpenCode 2.4.3 and Copilot CLI 1.0.120 were
run with this release's build; the installation guide lists what worked on each. Antigravity
CLI, Cursor, Gemini CLI and JetBrains have no recorded run for this release.

Rules a team declares:

- A project can declare its own rules in `standards[].match`: a pattern forbidden on added lines,
  a pattern a file must hold, or a protected path, each with severity `info`, `warn` or
  `error` and a message. `craft check` runs them on the changed files at every stage, so the
  commit gate, a Git hook from `--install-hook` and CI apply the same rules; an `error`
  finding fails the run. See [declared rules](docs/ROUTING.md#declared-rules).
- Declared rules also run while the agent works: a file it edits hears the rule findings
  `craft check` would give it now, in the same tool result, and the turn-end review lists
  those in every file the turn changed, a shell command's included, each with its severity. Both only report; each finding
  is said once until it is fixed.
- A rule the user states can be kept for the repository with `craft keep-rule --text "…"`
  and dropped with `--drop <id>`. Kept rules, and the check and review standards of the
  session's scope, now come back when a session starts, compacts or is cleared, also without a
  bound task; Claude and Codex hooks now run on `/clear`. See [kept rules](docs/SESSION.md#kept-rules).
- `review-prepare` puts the rules a review answers to in its snapshot: the project's declared
  standards whose scope covers the changed files, and the REVIEW.md at the root and in each
  folder above a changed file. Both are read from the base revision, so a change cannot loosen
  its own rules; a guide the change edits is marked. `--max-findings` and `--min-severity` bound what the review reports. `review-check`
  then requires each finding to name the standard or guide it rests on, or `null` for none,
  and the review to say which rules it checked and which it could not, and why. Snapshots
  prepared before this release are checked as before. An invalid project configuration now
  stops `review-prepare` instead of producing a review without the project's standards.
- Secret-file patterns, standards' `match.files` and plan scopes are matched in time that grows
  with the pattern and path lengths. A pattern with many `*` or `**`, declared in a project's
  configuration or passed as a search filter, made every Read hook take seconds; a declared
  pattern with 13 `*` took over 30 seconds. Which files each pattern matches is unchanged.

Safety:

- Safety rules now have an outcome, `allow`, `ask` or `forbid`. `safety.rules` adds a project
  rule with one (`forbid` when it names none) and `safety.outcomes` changes a built-in rule's;
  `safety.deny` still always forbids. Forced pushes, deleting a remote branch and reading secret
  files now ask: Claude Code, Copilot CLI and Antigravity hand the call to you, other hosts
  refuse it with a reason saying so. A built-in rule that forbids stands unless
  `safety.outcomes` or `safety.disables` names it; otherwise the most specific matching rule
  wins, the project's own first, so an `allow` rule passes what a broader rule or an asking
  built-in would stop. The strictest outcome applies to every command of a compound script,
  so approving a question never runs a forbidden command with it. `craft settings` shows each rule's outcome.
  See [safety policy](docs/SECURITY.md#safety-policy).
- Three built-in safety rules ask before a command reaches other people: `publish-release`
  (package, image and release publishing such as `npm publish`, `cargo publish`, `docker push`,
  `gh release create`), `deploy-environment` (`terraform apply`, `kubectl apply`,
  `helm upgrade`, cloud and hosting CLI deploys) and `post-to-code-host` (creating, merging or
  commenting on pull requests and issues, writing `gh`/`glab api` calls). Dry runs and reads
  pass, and `npx`, `bunx`, `pnpm dlx` and `npm exec` are seen through. On Codex, Gemini CLI and
  Cursor these commands are now refused with a reason until the project sets the rule's
  outcome to `allow` in `safety.outcomes` or allows a narrower command in `safety.rules`.
- The safety policy and the read-only review guard now read each shell command as Bash does
  as well as as written, so `\rm -rf`, `r\m`, `$'rm'`, `\gh pr create` and `cat .e\nv` meet
  the same rules as `rm -rf`, `gh pr create` and `cat .env`, and an escaped `\"` no longer
  hides the commands after its string. Windows drive paths keep their backslashes.
- The safety policy and the read-only review guard now read the commands inside `if`, `while`,
  `until`, `for` and `case` bodies, `{ … }` groups, `( … )` subshells and after `!`. Before,
  `if true; then rm -rf ~; fi` or `(git push --force)` met no rule at all.
- A project can ask that a tool call stop when Craft's safety hook cannot start, crashes or
  times out, with `"safety": {"hookFailure": "closed"}` (default `open`). `craft doctor`
  reports, per installed host, whether such a hook stops the call, and `craft doctor --fail-closed` sets it
  up: a blocking `PreToolUse` hook in `.claude/settings.local.json` for Claude Code,
  `failClosed` on Craft's entries in `.cursor/hooks.json`, and for Codex an entry it prints to
  add by hand. Copilot CLI and Gemini CLI have no such switch, and the adapter report says so.
  With `CRAFT_HOOK_FAILURE=closed`, Craft's launcher fails a before-tool hook it cannot run
  instead of letting the call through.
- The adapter report and `craft doctor` say how each host can switch hooks off and how to tell.
  `craft doctor` reports as problems `disableAllHooks` in a project's Claude Code settings or
  Craft's Copilot hook file, and a fail-closed hook whose install is gone after an update,
  which stops every tool call.
- `craft doctor` lists, per installed host, the shell commands the host's own settings forbid
  or ask about, from Claude Code permission rules, Codex `.rules` files and Gemini CLI policy
  files, each beside the outcome Craft gives the same command. It also names the host's allow
  rules for a command Craft still stops, such as a Codex approval of `gh pr create` that the
  `post-to-code-host` rule asks about, and says where it could not look: Copilot CLI's
  command-line rules, Cursor and managed settings.
- `craft config --sync --apply`, `craft service-setup` and `craft check --install-hook --apply`
  no longer write through a symbolic link a repository commits beside the file they replace.
  The pin was staged at a fixed name, so a link there made `--apply` overwrite a file outside
  the project; each write now stages in a new file that no existing entry can stand in for.

Presentations:

- The optional `craft-artifacts` package builds editable PowerPoint presentations from
  project-owned JSON and CSV files in `.craft/decks/` with `craft-artifacts deck build <name>`,
  run through the package's `support/craft-artifacts` launcher. The package ships its own
  `craft-artifacts` executable instead of `craft`, so other packages carry none of its code. Charts
  embed their data for Edit Data, tables have editable cells, and flow, timeline and sequence
  diagrams become shapes with attached connectors. A rebuild names the slides whose data
  changed and the slides that depend on them, and warns about text that likely overflows. A
  diagram can live in its own versioned `.json` file beside the deck. See the [runtime
  ownership deck](.craft/decks/runtime-ownership/deck.json).

Installation and updates:

- The installation guide starts with two first questions that need no tracker, configuration
  or workflow name. One asks where a value is calculated and which test covers it. The other
  asks for a story drafted from a loose request. It shows the answer to expect from each, and
  how to tell whether a package is absent, with guidance-only use covered too. Both were run in
  Claude Code 2.1.337 and Codex CLI 0.174.0.
- `craft doctor` says per package which version is installed and when, and which version the
  last hook ran. It tells a session still running an older version after the install (restart
  it) from one where no hook has run since the install (activation not observed yet, start a
  new session) and from Codex hooks still waiting for approval. Codex installs are judged by
  the time Codex cached the plugin. A Claude or Codex package older than the `craft` running
  the check is named with the host's update command.
- `craft doctor` accepts a package installed by a release before 0.0.10, whose launcher is
  still `bin/craft`: it reported the launcher missing, told you to reinstall and called the
  install blocking, although its hooks ran. It now passes and says installing the current
  release moves the launcher to `support/craft`.
- `distribution-next` is replaced by each publish instead of growing: it holds one commit with one
  set of native executables. Claude Code and Codex marketplace updates follow it; a clone of it
  updates with `git fetch --depth 1 origin distribution-next` and `git reset --hard FETCH_HEAD`,
  since `git pull` refuses the replaced branch.
- Release notes list the `craft` executable's size per target and the share its compiled language
  grammars take; `native-release.json` gives each target's executable bytes and the bytes of each
  static library it links.
- The installation guide lists the turn-end review as working in Claude Code 2.1.337: after an
  edit with no test run, a declared review standard held the turn and the model continued it,
  telling the user what stayed open.

Sessions and hosts:

- The turn-end review now reviews the session's own commits even when Git did not answer in
  time as the session started. A stop that Git did not answer reports `stopDeferred` in the
  hook decision and leaves its changes to the next stop.
- A search run while Craft is still indexing a project, such as right after the first session
  starts on it, is now told once that the index is not ready yet instead of getting no answer
  and no reason; later searches are answered once indexing completes. A lookup that finds the
  index held by that indexing now reports `route.reason` `index-busy`.
- On Copilot CLI, an edit made through `apply_patch` now names the files it writes, so routing,
  project standards and the safety policy see them. Copilot passes the patch as bare text,
  which Craft read as no file.
- A subagent's report, even without its wrapper, and a list of another repository's issues
  (`owner/repo#1 and #2`) no longer start a ticket intake.
- A bare number after `fix`, `implement` or `tackle` ("yes, fix 2 and document 1") picks one
  of the agent's numbered items and no longer starts a ticket intake; `fix #12`, `fix SHOP-12`
  and "start work on 12" still do.

## 0.0.10

This release makes Craft work much the same on each host it ships for. OpenCode and
Antigravity CLI get their own exports, with Craft's hooks; Copilot CLI gets prompt routing;
Antigravity's hooks run on Windows and its tool hooks reach the model; and every Craft command
the model is told to run names the package's bundled `craft` by its path, so it runs on hosts
that put nothing on `PATH`. Each package's launcher moves out of `bin/`, which Claude Desktop's
Cowork and claude.ai refuse. The installation guide now lists, per host, the host builds this
release ran in and which features worked there: Claude Code, Codex, Copilot CLI, OpenCode and
Antigravity CLI were run with this release's builds; Cursor, Gemini CLI and JetBrains have no
recorded run. No host session showed a turn-end review continuing the turn, so that feature is
listed as unverified on every host.

New hosts:

- OpenCode can use Craft: add the distribution clone's `opencode/skills` folder to `skills` and
  `opencode/plugin` to `plugins` in `opencode.json`. OpenCode lists every package's skills under
  package-prefixed names, and a skill runs its package's bundled `craft` from the clone. The
  plugin runs Craft's hooks: the safety policy refuses tool calls, the session and routing
  context and a resume after compaction reach the model as session instructions, context found
  at a tool call is added to its result, and a turn-end review continues the turn. Subagent
  sessions get the delegated work's standards. A project skill with the same ID as a Craft
  skill does not replace it.
- Antigravity CLI has its own export: `antigravity/plugins/<package>` on the distribution branch,
  installed with `agy plugin install`. Each plugin keeps its skills under package-prefixed names
  and runs Craft's hooks with the bundled `craft`: session context at start, prompt routing once
  per prompt, the safety policy and the `craft-review` shell guard before a command, and the
  turn-end review. Installing replaces a plugin converted from the Claude Code export, which
  kept skills only. Compaction checkpoints are not delivered there.
- In Antigravity, the standards, hints and answers Craft finds at a tool call, such as an
  edit that misses a declared standard, reach the model at its next model call, once. Before,
  Antigravity's tool hooks could not add context and they were not shown.
- Craft's Antigravity hooks run on Windows. Antigravity runs a hook command with `cmd` there,
  and each command now starts the plugin's `support\craft.cmd`. Before, the command was for `sh`
  only, so no hook ran and the shell guard was not enforced.

Hosts already supported:

- Each package's launcher moves from `bin/craft` and `bin\craft.cmd` to `support/craft` and
  `support\craft.cmd`. Claude Desktop's Cowork and claude.ai refuse a plugin with a top-level
  `bin/` folder, and Craft's plugins no longer have one. Every hook command names the new path,
  so Codex asks to approve Craft's hooks again after this update.
- In Copilot CLI, Craft's prompt routing reaches the model with each prompt: the work intake,
  routing hints and a task resume after compaction. Copilot CLI shows a prompt hook's context
  from 1.0.65, and from every installed package from 1.0.111. Before, Craft gave Copilot no
  context at a prompt.
- `craft doctor` and the session-start notice no longer say that `codex exec` prints `Failed`
  for every Craft hook it skips: it does so for a hook whose approval no longer matches the
  plugin, and skips a hook never approved, as after a first install, without a word.
- The Cursor, Copilot, Gemini CLI, JetBrains and AGENTS overlays no longer ship Craft's `docs/`
  and `schemas/` folders; their links to them name the release on GitHub. Merged into a project,
  those folders read as the project's own: Craft's ADRs appeared in `craft locate --decisions`,
  and an agent read Craft's contributing guide as the project's conventions.
- The Copilot overlay's `.github/copilot-instructions.md` names `AGENTS.md` at the repository
  root. Before, its link was relative to `.github/`, and Copilot CLI looked for the file one
  folder above the project.

What each host was checked with:

- The installation guide lists, for each shipped host integration, the host builds Craft was
  run in, by Craft release: when, how it was installed, whether the check loaded Craft in the
  host or only read release notes, which features worked, and a link to the evidence. Hosts
  with no recorded run, including Cursor, Gemini CLI and JetBrains, say so, and every host
  states why no minimum version is declared.
- Each export's adapter report lists what its host leaves out, read from the host table:
  prompt routing, context after compaction, standards for subagents, or hooks altogether. It
  no longer says that live host loading was not tested; host runs are listed under Verified
  hosts in the install guide.

Commands the model runs:

- Skills that run Craft say where the package's bundled `craft` is relative to the skill
  folder, and hooks name it by its path at session start and in the ticket and work intake
  commands. Before, a skill was told only `<package-root>`, and the intake told the model to
  run `craft`, which no host puts on `PATH`, so Antigravity could not run it.
- Every Craft command the model is told to run names the package's bundled `craft` by its path
  when Craft runs from an installed package: plan, task, check and approval steps, a held
  commit's reason, the next ready task and delegated task starts, not only the ticket and work
  intake. Before, these said `craft`, which ran only while the model still had the session's
  first message naming the launcher. The configure-service skill names the bundled `craft` for
  `service-setup` instead of a bare `craft`.

Ticket intake:

- A background task's notification, a reminder the host relays into the prompt, or a
  subagent's message in an `<agent-message>` block no longer starts a ticket intake for an
  issue it names, and the tracker URLs it quotes are not kept for the `craft service-setup`
  proposal. Only the user's own words around such a block name a ticket or a tracker. A closing
  tag the host writes with attributes (`</system-reminder id="…">`) now ends its block, so the
  user's text after it is read. A subagent's final report that Claude Code relays outside such
  a block can still start one (#243).
- Answering numbered options with "do 1", "go with 2" or "continue 3" no longer starts the
  ticket intake for issue 1, 2 or 3. After `do`, `go with` and `continue`, a ticket is named
  as `#176`, `issue 176` or a key such as `SHOP-12`; "start on 164" and "go ahead with 176"
  still name a bare number.
- The ticket intake shows the work plan's tasks as a complete example, with `dependsOn` and
  `acceptance` as lists, and `craft plan-create` refuses a single acceptance text by saying it
  must be a list.

Project Intelligence:

- `craft locate --callers` in JavaScript, TypeScript, Python and Go also finds a function passed
  or stored as a value by its bare name, such as `items.map(parseOrder)`, `sorted(xs, key=rank)`
  or `sort.Slice(xs, less)`. The name must be declared as a function or method, or imported by
  name, in the same file. Before, such a use was missing while the answer still reported
  complete coverage. Stored Project Intelligence for these languages is rebuilt on the next
  lookup.

## 0.0.9

This release carries a ticket's acceptance criteria through the work. The criteria an issue
lists become the required contract of the task that delivers it, and QA, product and
architecture readers see that contract and its evidence under the same criterion IDs. Tracker
and code-host responses (GitHub, GitHub Projects, GitLab, Jira, by CLI or MCP) are read into one
task and one change shape, and `craft service-setup` proposes a project's code host and tracker
setup from facts on the machine. A planned delivery now ends with an offer to review the commit
in a fresh context, and the commit gate no longer holds a commit whose content the checks
already passed. Each change is covered by tests and was tried against a build of this
release, the commit gate in a Claude Code session; whether the fresh-context review finds more
than a same-session review has not been measured.

Acceptance criteria from the ticket:

- `craft ticket --issue-data` keeps the acceptance criteria the issue body lists. A task tied
  to the issue (named with `--issue`, linked by its plan, or the session's recorded ticket)
  and started without a contract takes them as its required contract (`ac-1`, `ac-2`, …):
  completion needs evidence for each. Criteria the contract cannot hold are counted in it.
  `craft acceptance-view --session <id>` shows the bound task's contract and evidence to QA,
  product and architecture readers with the same criterion IDs, against its checkout or a
  build `--current-kind environment --current-identity <id>` names; `task-start` names that
  command.
- A plan task now carries the issue its plan links as its reference; before, only an issue
  the session had linked reached it.
- A Jira task whose description is rich text (Atlassian Document Format) now keeps that text as
  its body, with headings and lists in order, so its acceptance criteria reach the task contract
  and every role's acceptance view; before, such a body was `null` and its criteria were lost.

Trackers and code hosts:

- `craft operation --operation task.read --response <file>` turns the JSON a tracker read
  returned into one task shape for every setup (`github`, `github-project`, `gitlab`, `jira`, CLI
  or MCP): id, title, body, status, labels, priority, release and URL, with `null` where the
  tracker gave nothing. `craft ticket --issue-data` reads the issue through the same
  translation.
- `craft operation --response <file>` also translates a saved `task.search` result into a list
  of tasks in the `task.read` shape, and a saved `change.read` result into one change shape:
  id, title, status, base and head as `{ref, sha}`, and URL, for `gh pr view`, the GitHub MCP
  server and `glab mr view`, with `null` where the provider gave nothing. The GitHub `change.read`
  built-in now also asks `gh pr view` for the state, URL and branch names.
- A task now names its `repository`. A `github-project` search returns issues only, from every
  repository the Project holds, and `task.read` on `github-project` takes `repository` so a
  searched task reads back as the same issue; drafts and pull requests are no longer returned as
  tasks. GitHub MCP issue search adds `is:issue`, so it no longer returns pull requests.
- `craft service-setup` proposes the `codehost` and `tasks` service setup that facts on the
  machine support: the Git remote, issue, GitHub Project or Jira URLs named in the project's
  prompts or plans, `gh`/`glab`/`acli` on `PATH` and MCP tools the host reports. It shows the
  fact behind each choice, proposes nothing without one, and with `--apply` adds only missing
  bindings to `.craft/project.json`. A session start mentions a new proposal once, and `craft
  doctor` lists it. Prompts are not stored: hooks keep only the tracker's identity.

Commits and review:

- The commit gate lets a commit through when files were only staged since the declared checks
  passed and the commit takes the whole working tree, as with `git add -A && git commit` after
  an earlier attempt already staged them. Content the checks did not cover, a partly staged tree
  and untracked files are still held. `craft check` runs record a `content` identity for this;
  runs recorded by an earlier version are judged as before. Text that only names `git commit`,
  in quotes or a here-document, no longer counts as a commit.
- After a planned delivery, Craft offers a review of the commit with
  `craft-review:review-change` in a fresh context, handed only the commit range, the ticket and
  the project's rules, instead of `craft-delivery:review-code` on the uncommitted change. On
  Claude Code the offer names the `Agent` tool; on other hosts it asks for a separate agent
  where one can be started and otherwise says the review is not independent. `hosts/planning.json`
  gains a `reviewer` entry per host.

Codex:

- When Codex skips Craft's hooks because an update changed the plugin since they were trusted,
  `craft doctor`, the session-start notice and the Codex install guide now say that `codex exec`
  prints `Failed` for each skipped hook, so that output is recognized as a trust prompt rather
  than a Craft error.

## 0.0.8

This release lets work start from a ticket. When a prompt names an issue, Craft has the agent
state the ticket's facts and suggests delivering directly, planning first or asking the
ticket's open questions; a plan the user chooses is saved, approved as it stands and holds
edits until then. Trackers and code hosts plug in through named setups (`github`,
`github-project`, `gitlab`, `jira`), and the issue a session works on reaches its task, status
and review. Routing hints became lines the agent can act on, the stop review lists only what
applies to the change and only the session's own files, and projects can declare their own
secret files. Each of these is covered by fixtures and checked in Claude Code and Codex
sessions; whether agents keep standards more often with them has not been measured.

Upgrading:

- A Craft build older than this one rejects a project file that sets a `review` standard's
  `when` or `routing.ticketOffer`. In a project whose file uses `safety.secretFiles`, an older
  build's `craft settings`, `craft config` and Project Intelligence refresh stop with an
  error, and its hooks keep running without guarding the declared files. Update every
  machine and CI runner that reads the project file before using them.
- Plan approvals saved by an earlier version read as source unknown. Task evidence recorded by
  an earlier version reads as stale once; its checkpoints and test runs still compare as
  unchanged.

Work that starts from a ticket:

- A prompt that names a ticket (an issue or tracker URL, a tracker key, an issue named after a
  start-work phrase such as `start on 164` or `go ahead with #176`, or a `#164` outside a pull
  or merge request) has the agent state the ticket's facts to the new `craft ticket` command
  before editing. Craft suggests direct delivery, plan first or asking the ticket's open
  questions; on Claude Code the plan-first offer is asked with the question dialog. A plan the
  user accepts ends with a review offer once files changed. `routing.ticketOffer: false` turns
  it off.
- Work no ticket names is offered the same plan-or-direct choice once per session, at the
  first prompt asking for a change or else the first edit, and `craft ticket --work <name>`
  decides and plans it like a ticket, with the plan `work-<name>`.
- A numbered list after a start-work phrase, such as `go ahead with` followed by `1. Do the
  sessions`, does not start an intake for ticket `1`; a `#12` in the list still does.
- A request about a ticket that changes no code, such as writing its stories, auditing it,
  preparing a testing charter, reviewing it or asking about it, is told only to read the
  ticket, without the plan-or-direct choice; a later request to change it still gets that
  choice. The story, decision record or charter such a request writes, and a file Git ignores
  or excludes, are not offered the delivery choice for work with no ticket.
- `craft ticket --issue-data` for an issue whose status reads closed, done, resolved,
  cancelled or similar does not suggest direct delivery: it says `Craft suggests: confirm the
  ticket is still to be done (issue Done)` and asks the user before any edit. Deciding again
  without `--issue-data` keeps the issue linked and decides from the ticket's facts.
- Choosing "Plan first" leads to a saved work plan named after the ticket: `craft ticket`
  gives the exact `plan-create` command, and the user's approval is recorded against the plan
  as it stands. Until then, edit tools that write the repository's files, in the project or
  any of its worktrees, are refused in that session on Claude Code, Codex, Cursor, Copilot CLI
  and Gemini CLI; shell commands are not. A changed plan needs approval again.
- While a plan waits for approval, the turn's end names repository files a shell command or
  script changed, which the hold on edit tools does not stop, with the step that lets work go
  on. Each change is named once; files already changed when the user chose to plan first,
  files outside the repository, and changes after approval or after choosing to implement
  directly are not named.
- On Claude Code a plan is approved through the host's own question: the agent asks `Approve
  plan <id> revision <n>?` and Craft records the user's `Approve` answer against that revision
  with the source `host-observed`. An answer for an older revision approves nothing. Other
  hosts keep `craft ticket --approve`, which records `user` when the session's hooks are seen
  to run and no agent shell command ran it, and `agent` otherwise. The hold on edits,
  `craft plan --plan <id> --session <id>` and the open plans a session start lists show the
  source, and an approval the agent reported is not worded as the user's. The approval digest
  and revision rules are unchanged. Each export's `SETUP.json` and `adapter-report.json` list
  the host's question, approval and task list support as `planningSupport`.
- Work plans created in a linked Git worktree are kept in the main checkout's
  `.craft/state/plans`, shared by every worktree of the repository, and session start shows
  each open plan's tasks done of total.
- A work plan closes itself when its last task finishes: the `task-step`, `plan-integrate` or
  `plan-update` that leaves every task completed and integrated, or abandoned, marks it
  `completed` and shows `Plan <id>: completed (n of m tasks)`. Plans an earlier version left
  open with every task done are closed at the next session start. A plan with a ready, held,
  escalated or unintegrated task stays open, and a `plan-update` that adds a task or sets one
  back to `pending` reopens it.
- `task-start --plan` claims a plan task whose id an earlier task in the same session used,
  once that earlier task is completed or its plan no longer holds it in this session, instead
  of answering `task identity already has a different goal`. A task started without a plan,
  or one an earlier plan still holds, keeps refusing a changed goal. A `plan-update` task with
  an unknown field names that field.

Trackers and code hosts:

- A service binding can name a setup instead of writing out its mappings: `github` (issues and
  pull requests through `gh` or the GitHub MCP server), `github-project` (issues with their
  Project's status, priority and release through `gh`), `gitlab` (issues and merge requests
  through `glab`) or `jira` (work items through Atlassian `acli` or the Atlassian MCP server).
  Each supplies `task.read` and `task.search`, and task plans add `response.fields`, where the
  shared task fields sit in that tracker's response, so changing trackers changes only the
  binding. Bindings without a setup plan as before. The `github-project` search leaves out
  the Project's draft items, and a renamed Project field the Project lacks reads `null`.
- With a tasks setup, the ticket intake names the setup's read for the issue, and `craft
  ticket --issue-data <file>` keeps the issue's id, title, status and URL from the JSON that
  read returned. The task the session starts carries the issue, `craft session` shows it, and
  `review-prepare --session <id>` and its publication plan name it; `task-start --issue` and
  `review-prepare --issue` name another one. Craft never reads the tracker itself. A
  `task.read` id that is not a number says it takes an issue number.
- `acceptance:` and `qa:invalid-probes` errors from `craft acceptance-view`, `task-start
  --contract` and `task-step --acceptance-evidence` name the entry and field that failed and
  what it takes, after the unchanged reason: `acceptance:invalid-value at
  context.sources[0].kind: one of request, …`. `docs/ACCEPTANCE.md` lists the source kinds and
  how a probe links its evidence.

Guidance that fits the work:

- Routing hints are lines to act on instead of JSON naming skills. A prompt hint names the
  project's own skills and each standard with what keeps it: the command and its `craft check
  --stage`, the anchor it is checked against, or its review checklist. It says `next: open
  <skill>` only for a skill of the project's own. Other package skill names and the default
  `main` execution are not shown, and a hint that would say nothing else is not sent.
  `craft route` still reports the route's `next`.
- A `story`, `explore`, `plan` or `locate` prompt does not list standards that run a command
  or check commit messages, unless the standard's `scope.intents` names that work. In those
  sessions the first edit of each file gets a routing hint with the standards covering it,
  those included.
- A `review` standard can declare `when`: `behavior`, `structure` or `prose`. The stop review
  then lists it only when a changed file in its scope holds one of those facts, so a
  test-only change does not ask for a changelog line and a change without comments or docs
  does not ask about its wording. A standard without `when` is listed as before.
- On Claude Code the user sees the stop review as the hook's message, not only the agent.
- On Claude Code and Codex the stop review counts an uncommitted file as the session's change
  only when it was written while one of the session's tool calls ran. Another session editing
  the same checkout, or a person editing by hand, is not reviewed as this session's work.
- A search command whose double-quoted pattern holds a backslash, such as `grep -n
  "STANDARDS\b" AGENTS.md`, reads the pattern as Bash does: the answer after that search names
  `STANDARDS` instead of looking up `STANDARDSb`.

Secrets and the safety policy:

- An organization, user or project file can add its own secret-file patterns under
  `safety.secretFiles`, such as `{"id": "vault-files", "pattern": "*.vault"}` or a path ending
  like `.acme/token`. The `read-secret-file` rule asks about or refuses reads of those files as
  it does for `.env`, and `craft locate`, Project Intelligence, standards checks and the stop
  review do not read them. Entries merge by `id` across layers; `craft settings` and
  `craft config --explain` show which layer added each one.
- `craft doctor --deny-secret-files` writes Claude Code's deny rules for secret files
  (`Read(**/.env)` and the others doctor offers) into `.claude/settings.local.json`. Existing
  keys and `allow`, `ask` and `deny` rules are kept, and a rule already listed is not added
  again. Without the option doctor still writes nothing.
- The safety policy still refuses a recursive delete whose target holds a variable or
  substitution, such as `rm -rf "$SCRATCH/clone"`. The refusal now names the target and says
  that the path written out passes when it lies strictly below a temporary directory, such as
  the host's scratch directory, or inside the project.
- `craft doctor` explains that Claude Code shows any refused tool call as
  `PreToolUse:<tool> hook error: <reason>`, for Craft's refusals and other hooks alike: the
  call was refused by policy, not by a failed hook.

Sessions, tasks and Git:

- `craft task-step` does not warn "task evidence is stale" after every step. Repository
  snapshots read only the files Git reports as changed or untracked, so checkpoints in
  repositories larger than 16 MB are complete instead of "repository inspection incomplete".
  The warning appears only when the source, task contract or checked-out branch changed after
  the evidence was recorded, and says what changed and what to rerun.
- `craft task-step --complete` no longer needs `--next`, and a missing option is named by its
  option, such as `--next` or `--target`.
- `task-step`, `session`, `context-report`, `task-offer` and `task-action-check` find the
  packages the host installed beside the running runtime, including when a host runs the
  bundled executable directly, as Codex does; `--bundle` is needed only for a package
  installed elsewhere.
- The commits a session's shell command makes are told from the reflog's times, so the
  turn-end review covers every commit the command made, not only the last. When Git did not
  say where `HEAD` was before a commit command that then failed, an earlier commit is not
  taken as the session's.
- When Git does not answer in time, Craft says so instead of guessing: commands that need the
  task binding fail with "Git did not answer in time; the task binding to the current checkout
  could not be confirmed"; a claimed action proposal says the repository source could not be
  observed; the source is not reported as changed; a `task-step` leaves the task's freshness
  unknown; a checkpoint is refused with "Source could not be observed" or "Accepted source was
  not observed"; the commits of the command are read at the next turn end; and a turn-end
  review says nothing and records nothing, so the next turn end reviews the same changes.
  Before, a slow Git could record a review with findings missing.
- Session status and `task-start` no longer carry `modelAdvice`, and status no longer
  recommends a model escalation: an exhausted attempt budget returns control with its failure
  evidence.

Install, commands and configuration:

- `docs/INSTALL.md` describes installing Craft into Antigravity CLI: `agy plugin install` on
  each Claude Code plugin folder of the distribution loads its skills, without hooks; the Craft
  marketplace file cannot be installed there.
- A field of `.craft/project.json` that this Craft build does not know no longer makes every
  hook fail. Hooks leave the field out, apply the rest of the file and name the field once
  when a session starts. `craft validate`, `craft config` and `craft doctor` still report it.
- `craft doctor` reports an install as not visible from this environment when retained hook
  runs show the host was used, naming `CLAUDE_CONFIG_DIR` or `CODEX_HOME` instead of saying
  not installed. The invoking host is listed first when identified, with `--host` to override.
- `craft <command> --help` and `craft help <command>` show that command's usage for every
  listed command; `route`, `lookup`, `plan-next`, `plan-release`, `session-advice`,
  `prepare-services` and `operation` printed the whole command list.
- `checkpoint-save`, `checkpoint-read`, `worker-status`, `task-offer`, `workspace-clean`,
  `grounded-context`, `session-attempt` and `model-advice` leave `craft --help`, the usage line
  and the command reference, and `craft permissions` no longer suggests `checkpoint-read`. The
  `efficiency.attempts`, `efficiency.review` and `efficiency.delegation` settings leave the
  configuration reference. All of them still work as before when called or set; the automatic
  checkpoint is unchanged.

## 0.0.7

This release makes what Craft already shipped work from the first install and hold in real
sessions. With no configuration, the safety policy is on and a project is held to the
standards its own files state; files that commonly hold secrets stay out of the model's
context; a declared check runs the same way in the agent's commit, a Git pre-commit hook and
CI; organization and user layers reach CI runners and teammates through a committed copy; and
hooks that had failed, repeated themselves or answered wrongly now stay within what each host
documents. Each of these is covered by fixtures, and one scenario runs them together through
Claude Code's and Codex's own hook payloads. That agents keep declared standards more often,
or leave less debt, with Craft than without it is the goal and has not been measured.

Works with no configuration:

- The safety policy is on with no configuration: a destructive shell command is refused in a
  project that declares nothing. `"safety": {"enabled": false}` in the project, organization
  or user file turns it off, and `disables` leaves single rules out. A project that relied on
  the policy being off until enabled now sees those commands refused.
- A project that declares no standards is held to the ones its own files state: what
  `craft standards --propose` lists is in effect without being copied, as a `detected` layer
  beneath the organization and user files. Commit, changelog and decision-record formats are
  checked, contributor documents advised, and lint and format commands run by `craft check`
  when it is called; no hook starts them. Standards the project declares replace them, and
  `routing.conventionProposals: false` turns this off. The session-start line now says what
  is in effect instead of what could be accepted. In `craft config --json`, `order` and
  `layers` carry the `detected` layer.
- The conventions scan recognizes more: TypeScript (`tsconfig.json`), mypy, Pyright, and
  Checkstyle, Spotless, ktlint and detekt through the project's Gradle or Maven build. A Go
  module and a .NET project are advised of `go vet` and `dotnet format`, which `craft check`
  runs only once the project declares them. It also proposes a format the project keeps without naming it: Conventional
  Commits when four in five of the last commit subjects follow it, Keep a Changelog and MADR
  or Nygard decision records when the existing files already pass the check.
- A folder holding several repositories works as one workspace: opened there, a session is
  held to each repository's own standards within that repository's folder, with one `.craft`
  at the workspace root. The stop review reads every member repository and names its files
  from the workspace root, and the commit check reads the repository a commit was just made in.
- A changelog, version or Gherkin standard with a folder in `scope.paths` checks its own
  files inside that folder (`CHANGELOG.md`, manifests, `*.feature`) instead of every file
  there; a path that names one file still selects it. In a workspace this kept a member
  repository's changelog format from being reported on its other documents.
- A session stays with the project it was opened in. On Claude Code a hook reads the project
  from the directory the host was opened in, so a shell that moved into another repository no
  longer starts a second session record there. A command run without `--root` from a
  subfolder works on the project around it instead of creating `.craft` in the subfolder.

Files that hold secrets:

- The safety policy keeps files that commonly hold secrets out of the model's context: a new
  built-in rule, `read-secret-file`, catches reading `.env` files, private keys, credential
  and token files and Terraform state through a file read, a search, an edit of an existing
  one or a shell command such as `cat .env`, inside or outside the project. Claude Code asks
  you before the read; Codex, Cursor, Copilot CLI and Gemini CLI refuse it. Templates such as
  `.env.example`, public keys and certificates, test fixtures and `source .env` pass. The rule
  is on with the policy; `"safety": {"disables": ["read-secret-file"]}` leaves it out.
- Craft no longer reads files that commonly hold secrets itself: `craft locate` skips them
  and counts them under `skipped.secret`, Project Intelligence does not index them, and
  standards checks and the stop review leave them unread, so no Craft answer or finding
  quotes a line of a `.env` file, key or credentials file.
- `craft doctor` says whether Claude Code's own deny rules also keep `.env` files from the
  model while the secret-file rule is in force, and when none does, prints a
  `permissions.deny` snippet to add. Craft's rule is a hook guardrail; the host's deny rules
  and sandbox are the boundary. Doctor writes nothing.
- `craft doctor` also says what Codex and Cursor keep from the model themselves while the
  secret-file rule is in force: for Codex, whether the permission profile `config.toml`
  selects by default denies a `.env` path, with the entry to add when it does not; for a
  Cursor overlay, whether `.cursorignore` takes `.env` files back out of what Cursor ignores
  by default. The checks are `secret-files-codex` and `secret-files-cursor`. Doctor writes
  nothing.

The same checks at every gate:

- An agent's `git commit` now waits for the project's declared commit-stage checks: while one
  covers a changed file and has not passed on the current files in a `craft check --session`
  run, the hook refuses the commit and names the command to run. The hook runs no check
  itself. `routing.commitGate: false` turns this off; projects that declare no check of the
  commit or step stage see no change.
- `craft check --install-hook` previews a Git pre-commit hook that runs the project's declared
  commit-stage checks, and writes it with `--apply`. Where husky, lefthook, the pre-commit
  framework, `core.hooksPath` or another hook owns pre-commit, it prints the line to add there
  and writes nothing.
- `craft check --ci-snippet github` or `gitlab` prints a CI job that installs this Craft
  release, verifies it and runs the declared checks of the `ci` stage for the pull or merge
  request's changes.
- `craft check --base <ref>` also checks the files committed since the ref's merge base with
  `HEAD`, so a pull-request stage run covers the whole change instead of finding nothing on a
  clean tree. `craft check` now finds the changed files when the project's root is a folder
  below the top of its repository, or a workspace folder holding several repositories. Before,
  it read paths from the repository top and could run another module's checks, or none.
- A declared check can take the changed files: an argument that is exactly `{changedFiles}`
  becomes the files the check covers, named from its directory, so a formatter or linter
  reads only what changed. A check with no such file is reported as skipped and never as
  passed.
- `craft session` shows the session's last `craft check` run: its result, stage and counts,
  and whether the tree changed since, so a passed check is not taken for the current code.

Layers reach CI and teammates:

- `craft config --sync` previews copying the machine's organization configuration to
  `.craft/organization.json`, and writes it with `--apply`. Committed, that copy is the
  organization layer on machines without the organization file, such as CI runners and
  teammates' laptops, so its standards, checks and safety rules hold there too. Where the
  machine has its own file, that file still wins, and `craft config` and `craft doctor` say
  when the committed copy differs from it.
- `craft settings` lists the organization and user layers with where each was read from,
  `craft doctor` names the layers the settings come from, and `craft route` names the layer of
  each standard the project does not declare itself.
- `schemas/layer.schema.json` describes an organization or user configuration file for editor
  completion: the project schema without the fields that name one repository.

Feedback during a session:

- At the end of a turn, Claude Code, Codex and Gemini CLI show one next step beside the session
  summary when Craft knows one: `craft check --stage commit` when a declared check covers files
  the turn changed and has not run since; a required acceptance criterion of the session's task
  that has no evidence yet; the next ready task of its Craft work plan once its task is
  completed; or, when the host reports the context window past `efficiency.context.compactAt`,
  whether to compact now or save a checkpoint first. It is said once while it applies;
  `efficiency.advice.nextStep: false` turns it off.
- `craft doctor` checks Claude Code's status line, through which Craft sees context usage:
  without one it offers the `host-setup --apply` command (it writes nothing itself), and a
  status line still running a removed or older Craft after an update is reported with the
  command to set instead. A custom status line is left alone.
- The stop review reads as a short list, one line per finding and per review item, instead of
  a sentence followed by raw JSON, and is smaller for the same items. In Claude Code it
  continues the turn as hook feedback (Claude Code 2.1.163 or later) instead of being
  shown as "Stop hook error".
- A standards finding for a written file is reported once per session: further writes that
  leave it in place report only new findings, instead of repeating every finding on every
  write. A file reverted outside an edit (for example by `git checkout`) or deleted no longer
  keeps its findings open: the stop review checks it again, and the session summary counts
  them fixed.
- A file a shell command writes by name (an output redirection, `tee`, `sed -i`, `perl -i`,
  or the destination of `cp` and `mv`) gets the routing hint and the standards check an edit
  gets, in the same tool call, instead of waiting for the stop review. Scripts and generators
  are still checked at the stop.
- A prompt that only relays text from the host, such as a background task's completion notice,
  a subagent's or another session's report, or a reminder, no longer gets a routing hint or
  changes the session's intent. Before, the relayed text was read as the user's request and
  could route, say, a finished test run as testing-only work. A prohibition such as "do not
  repeat work that is already complete" no longer reads as a question either, so a
  "continue the task" prompt keeps the change it continues and its edits keep their hints.
- Prompt routing recognizes five more wordings: "execute the … suite" as a check run, "does
  the test suite cover …" as verification, "give me a charter / test scenarios / options"
  by what is asked for, "what depends on / calls / imports / uses …" as a lookup, and
  "document … in an ADR" as an ADR. Before, these prompts got no routing hint.

Hooks and the safety policy hold:

- A command the safety policy or a read-only review refuses on Claude Code is answered as a
  permission decision, so the model sees Craft's reason without the whole hook command printed
  in front of it. Claude Code (2.1.325) still labels the refusal `PreToolUse:Bash hook error`.
  The launcher still exits 2 when the bundled runtime cannot start.
- The safety policy holds with any Craft package installed, not only `craft-delivery`; it also
  refuses `xargs rm -r` (targets read from input), `find -delete` and `find -exec rm -r` from
  outside the project or from its root with no narrowing test, and a push that deletes a
  remote branch or tag (new rule `delete-remote-branch`). A recursive delete strictly below a
  temporary directory (`$TMPDIR`, `/tmp`, `/var/tmp`), such as a host's scratch directory, is
  no longer refused. A project reached through a link is recognized under both of its paths,
  and on Windows a drive or network path outside the project, which had passed as inside, is
  refused.
- A hook no longer fails with "hook input exceeds 64 KiB" when the host sends a large payload,
  such as the text of a large file just read. Hooks read up to 1 MiB; above that, a hook with
  nothing to enforce stays silent, and before a shell command the safety policy denies what it
  could not read, where until now such a command was not checked at all.
- The safety policy and the read-only review guard no longer refuse a command for what the
  text of a here-document says: the text is data unless a shell is named on the line that
  opens it. Substitutions in a document with an unquoted delimiter are still read.
- In Codex, the first session after Craft's hooks run again says once how many earlier
  sessions in the project ran without them, and whether a Craft update preceded the gap: Codex
  skips a plugin's hooks after every update until they are trusted again, and its app and IDE
  extension do not say so. `craft doctor` reports the same count, and its advice names both
  places to trust hooks: `/hooks` in the terminal, Settings → Hooks in the app and extension.
- `craft doctor` counts, per host, hook runs that gave no answer because their input was too
  large, unreadable or not JSON, or because the hook failed, and names the last one. The
  session summary and `craft session` count the session's hook failures. Before, such a hook
  was silent and looked like one with nothing to say.
- `craft`'s version response (`{"formatVersion":1,"operation":"version"}` on stdin) lists
  `templates`: each model-facing text a hook gives, by a stable id with the SHA-256 of its
  exact wording. An eval report may record them in `templates`, and `npm run eval:report`
  checks and echoes them. The wording the model receives is unchanged.

Fixed:

- The stop review counts a commit as the session's work only when a shell command of that
  session made it. A commit another session made in the same checkout, or one the user made by
  hand, had held this session's stop with review items for files it never touched; a file the
  session committed that another commit in the same range also changed is left out.
- `project-evidence` and the status line run from a subfolder without `--root` work on the
  project around it, as other commands and hooks do: they had kept separate state and a
  second Project Intelligence index under that subfolder. `state-clean` now removes idle
  sessions that hold a test-run, check-run, stop-review, resume or status-line record; it had
  kept them as holding an unrecognized file.
- The stop review no longer reports debt markers that sit inside a string literal (also Rust
  raw strings) or a Markdown code span: a TODO in a test's fixture text, or documentation
  naming `eslint-disable` or `#[ignore]`, had been reported as added debt.
- A test command whose output is piped into a filter such as `tail` or `grep` is no longer
  reported as having executed no test when the summary left in view is an empty one: such a
  run is `unknown` (`cut-output`) unless the output shows a failure. `cargo test | tail -4`
  had been reported as checking nothing although its tests ran.
- Fixed: the stop review of a project whose root is a folder below the top of its repository
  read changed files from the wrong place and reviewed nothing. It now reviews that project's
  files and leaves its neighbours' alone.

## 0.0.6

This release lets an organization or a user declare a baseline once that every project
inherits, runs the checks a project declares at the stage it chose, refuses destructive shell
commands where a project turns that on, proposes standards from the convention files a project
already has, and shows in one line what Craft did in a session. Each of these is covered by
fixtures, and one scenario runs them together through Claude Code's and Codex's own hook
payloads. That agents keep declared standards more often, or leave less debt, with Craft than
without it is the goal and has not been measured.

One baseline for every project:

- An organization file and a user file declare a baseline every project inherits: switches,
  standards with their checks, the safety policy, execution profiles. The project overrides
  only what differs; `standards` and `safety.deny` merge by `id`, and an entry with
  `"disabled": true` removes an inherited one. `craft config` lists the layers and each value
  one set over another, `--explain` every effective value with its layer. The organization
  file is read from `CRAFT_ORGANIZATION_CONFIG` or, on Linux and macOS, a fixed location; the user
  file is `~/.config/craft/preferences.json`, which now also takes standards, safety and
  execution. A layer or project file that cannot be used is an error naming the file; while
  it lasts, the review package's shell guard refuses shell commands in the projects it covers.
- A switch or section the running build does not know in the organization or user file is
  left out and named by `craft config` and `craft doctor` instead of stopping every command
  and hook, so one file serves installed builds of different versions. The project file
  stays strict, and so does a known field with a value it cannot take.

The project's own checks:

- `craft check` runs the checks a project declares (`modules[].checks` and the `run` command
  of its standards) for the changed files, without a shell and each within a time bound. A
  check can name the `stage` it belongs to (`step`, `commit`, `pr`, `ci`); a run executes the
  checks up to the stage asked for and lists later ones as left to their stage, never as
  passed. Results carry the source digest of the tree they ran on; a test command that
  executed no test does not pass. A test command it runs in a session is recorded against the
  tree it started on, and a check history that cannot be written is reported in `recordErrors`
  without discarding the results. `routing.projectChecks: false` turns the command off.

Safety policy:

- An opt-in safety policy refuses destructive shell commands before they run on Claude Code,
  Codex, Cursor, Copilot CLI and Gemini CLI: recursive deletes outside the project or of its
  root, forced pushes, Git commands that discard uncommitted work, and privileged or
  system-level commands. `safety.enabled` turns it on, `safety.disables` leaves rules out and
  `safety.deny` adds the project's own by leading words. It only refuses and never approves a
  command; `craft settings` lists the rules in force and the session summary counts refusals.

Standards from existing conventions:

- `craft standards --propose` lists standards a project's existing files already support, ready
  to copy into `.craft/project.json`: conventions named in agent instructions or
  `CONTRIBUTING.md` that Craft checks, lint, format and type-check commands from package
  scripts and tool configuration, the contributor document and `.editorconfig`. Each proposal
  shows the files that support it; nothing is active until it is copied, and the command
  writes nothing.
- A session that starts in a project with no declared standards says once how many its own
  files support and that `craft standards --propose` lists them; the same set is not named
  again. Standards inherited from an organization or user file do not count as the project's
  declarations, and what they already cover is not proposed. `routing.conventionProposals:
  false` turns this off. The record of what was named is kept in `.craft/state/notices/`, a
  new shared state folder that `craft state-clean` measures.

Session summary and context budget:

- When a turn ends, Claude Code, Codex and Gemini CLI show one line on what Craft did in the
  session: standards findings raised and fixed, test runs that ran no test, lookups answered
  from the project index and contexts restored after compaction. Nothing happened, or nothing changed
  since the line was last shown: no line. `craft session` prints the same line and counts on
  every host (`delivered` in `--json`); `routing.sessionSummary: false` turns the line off.
- A hook answer carries at most 9,000 bytes of context on every host, down from 12,000
  characters, which was over the cap past which Claude Code, Codex and Copilot replace or cut
  a hook's context. A context over the ceiling now loses whole pieces, least important first,
  and names them in one line, instead of being cut mid-text; the session identity and a
  resumed task are kept longest.
- Hook answers from Project Intelligence are bounded per session: an answer with the same
  text is given once per context window, and a window receives at most 16 KiB of answers. A
  compaction starts a new window. Needs `routing.sessionRecords`.
- Sessions keep a `delivered.json` record of counts (never delivered text); `craft
  state-clean` treats it as a Craft record. `host.hook` telemetry events add `contextBytes`,
  `droppedPieces` and `heldAnswers`.
- `npm run overhead` replays a long session with repeated questions and searches; the
  overhead budget test fails when its total or any single hook answer passes its ceiling.

Hooks and hosts:

- The stop review covers work that passed no edit hook and work already committed: a file a
  shell command or a script wrote gets its anchor check at the stop, and files in commits the
  session made since its previous stop are reviewed like uncommitted ones. Before, a turn
  that wrote through the shell and committed ended with no review at all. Commits that
  arrive by a pull, merge, checkout, rebase or reset are not taken for the session's work.
- Prompt and edit hints name only skills of Craft packages the host installed beside the
  package whose hook runs: a plugin cache's sibling packages (Claude Code, Codex) minus those
  the host's settings turn off, or the package folders of a project overlay. A route whose
  every skill belongs to a package that is not installed says nothing unless it carries a
  standard, a bound task or a missing input. Such routes report `skillAvailability:
  "installed-packages"` and list what was left out in `skillSources` with status
  `not-installed`; `craft route` on the command line is unchanged (`not-verified`).
- `craft doctor` compares each Codex hook approval with the installed plugin content and says
  when an update left the approvals behind: Codex then skips every Craft hook without a
  message until they are approved again in `/hooks`. A hook event of another version no
  longer counts as the installed one running, and doctor reports the configuration layers:
  a file that cannot be used, and a safety policy that is on while no hook of an installed
  host is known to have run in the project.
- `craft doctor` reports Codex plugins that `config.toml` enables but the plugin cache does
  not hold as a problem with the `codex plugin add` command to run, instead of "not
  installed". For a host with no install found it still names the last hook event the project
  recorded for that host.
- Cursor: a Craft hook with nothing to say now answers `preToolUse` with `{"permission":"allow"}`
  and `beforeSubmitPrompt` with `{"continue":true}` instead of empty output. Cursor blocks a
  permission hook whose answer does not match its schema; `allow` stays advisory there. The
  launcher's answer without a bundled runtime does the same.

Project Intelligence and speed:

- Hooks and lookups that ask Git start fewer processes and no longer wait for one after
  another: a source inventory starts two Git listings together instead of three queries in
  a row, and a worktree snapshot runs its three queries at once. Where starting a process is
  slow, on Windows most of all, the turn-end, session-start, search and lookup hooks answer
  sooner.
- A refresh whose file or time budget is spent no longer reads and hashes every source it
  has not indexed yet; it defers them unread. A first lookup in a large project stays within
  its budget instead of reading the whole project. `bytesScanned` counts only sources read.
- Index warm-up keeps one store connection for all its chunks, so each chunk releases the
  store sooner for a waiting lookup.

Platforms:

- Bundles carry a native executable for Linux on arm64 (glibc), next to Linux x86-64, macOS
  on Apple Silicon and Windows x86-64. Hooks, routing and commands now run on arm64 Linux
  machines, containers and cloud instances, where every package was inactive before.

Upgrading:

- Codex binds a hook approval to the plugin's content, so after this update, as after every
  one, it skips every Craft hook without a message until they are approved again in `/hooks`.
  `craft doctor` now says when that is the case.
- `~/.config/craft/preferences.json` is read by every installed Craft build. Builds before
  0.0.6 stop on a field they do not know: update every installed package before adding
  standards, safety, execution or new switches to that file.
- A hook answer now carries at most 9,000 bytes of context; a longer one names the pieces it
  left out.

Known limits:

- The safety policy judges a command by its words: `xargs rm -rf`, `find -delete`, deleting a
  remote branch by push, interpreters (`python -c`, `node -e`) and scripts on disk are not
  recognized, and symbolic links are not resolved. It is evaluated by `craft-delivery`'s
  hook, so a host without that package has no policy.
- `craft check` has no scope against a base branch: in CI, name the files with `--file` or
  run everything with `--all`.
- A CI runner or teammate without the organization or user file sees the project's own
  configuration alone.
- The stop review places changed files relative to the repository's top level; a project
  whose root is a folder below it is not reviewed correctly.
- A file written by a shell command is checked when the turn ends, not when it is written,
  and gets no routing hint.
- A test run is read from the runner's summary in the tool result. Output cut before the
  summary, for example by `| tail` or `| grep`, is recorded as `unknown`, or as a run of no
  test when the last summary left is an empty test binary's.
- Restoring standards and test status after compaction is exercised live on Claude Code; on
  Codex it is covered by the hook-payload scenario only. Cursor, Copilot CLI and Gemini CLI
  are built from their published hook references and tested by payload fixtures.
- The Linux arm64 executable is built and tested in CI; no host was run on it.

## 0.0.5

This release lets a project declare its own standards and skills, checks what can be checked
without a model while the agent works, and records the test runs the agent actually made.
Each check, routing decision and hook response is covered by fixtures, and one scenario runs
every standards and evidence feature through Claude Code's and Codex's own hook payloads.
That agents keep declared standards more often, or leave less debt, with Craft than without
it is the goal and has not been measured.

Project standards:

- `.craft/project.json` declares the project's own standards in `standards`: a file, a folder
  or an established standard by name, scoped by module, language, layer, path or kind of
  work (`story`, `plan`, `verify`, …), at level `advise`, `check` or `review`. Routes and edit
  hints name the standards that apply, with a one-line summary instead of their content.
- Eight standards are checked without a model: `conventional-commits`, `keep-a-changelog`,
  `semantic-versioning`, `adr-according-to-nygard`, `madr`, `gherkin`, `ears-requirements` and
  `connextra-user-story` (aliases `semver`, `nygard-adr`, `ears`, `connextra`). After a file
  in a checked standard's scope is written, or a shell command makes a Git commit, unmet
  required elements are reported in the same tool result; the tool is never blocked.
  `routing.standardChecks: false` turns the checks off.
- Any id of the Apache-2.0 Semantic Anchors catalog, embedded from a pinned commit, can be
  named as an anchor at `advise` or `review`; routes show its title. The native bundle
  carries the catalog's licence and notice. Naming `clean-code` is rejected with the reason:
  models do not agree on what it requires.
- `anchors.catalogs` in `.craft/project.json` lists the project's own anchor catalog files.
  Their entries add names, or replace a Craft or catalog entry with the same id, and may reuse
  one of Craft's checks.
- `anchors.defaults: true` adds Craft's anchors for the kind of work to routes, advised and
  never checked: `invest` and `moscow` for stories, `adr-according-to-nygard` for plans,
  `testing-pyramid` and `bdd-given-when-then` for verification, `testing-pyramid` and
  `kiss-principle` for review, `conventional-commits` and `kiss-principle` for
  implementation. A declared standard for the kind of work replaces them; `anchors.disables`
  drops single anchors. Defaults are off unless a project turns them on.
- `hexagonal-architecture` (alias `ports-and-adapters`) and `clean-architecture` are checked
  against the declared modules. When a source file is written, each import the change adds
  that points into a declared module outside the file's module's `dependsOn` is reported.
  Imports already present at `HEAD`, modules without `dependsOn`, and imports Craft cannot
  place in the project are not reported. Rust, Go, Java, TypeScript/JavaScript and Python
  imports are placed. A project anchor with `"check": "module-dependencies"` applies the rule
  under its own name.
- `craft anchors` lists the anchors a project can name with the source each resolves to;
  `--search` searches the catalog by id, title, category or role.
- `craft standards` lists the declared standards, with each anchor's source, and runs the same checks on `--file` and
  `--commit-message`, exiting non-zero when a standard is not met.
- When a turn ends after changing files, hosts that continue a turn from a stop hook
  (Claude Code, Codex, Copilot CLI, Gemini CLI, Cursor) get one summary of what the changes
  introduced: module dependency findings, the declared `review` items of the changed scope
  and, with `routing.debtMarkers: true`, new TODO/FIXME comments, lint suppressions, skipped
  tests and removed assertions against `HEAD`. Each item is said once per session; a stop is
  never held twice in a row. `routing.stopReview: false` turns it off.
- Worker briefs from `plan-assign` and `plan-envelope --brief` carry the project standards of
  the task's files and owned paths in `standards`, as a route there shows them.
- Subagents that Claude Code, Codex or Copilot CLI start themselves receive the project
  standards of the delegating session's work and bound task as context. Nothing is added
  when the session has no established work or the project declares no standards.
- `craft doctor` reports, from files only, whether Claude Code and Codex would run each
  installed Craft package for the project (enabled, bundled runtime digest, Codex trust and
  hook approvals at the newest cached version, duplicate registrations, last hook event and
  its version) and checks the
  runtime behind Cursor, Copilot CLI and Gemini CLI overlays. It exits 1 only when an
  enabled package cannot run.
- Test commands the agent runs are observed from the host's tool result: the runner's summary
  decides (`cargo`, `node --test`, pytest, unittest, vitest, jest, Maven), a run in which no
  test executed is failed, and output Craft does not recognize is `unknown`, never passed. A
  run that checked nothing does not override an earlier pass or failure on the same tree. A
  clean exit that ran no test is reported in the tool result; a resumed session names whether
  its last run still matches the tree. Claude Code failure events (`PostToolUseFailure`), Cursor
  and Copilot CLI `postToolUseFailure` are registered for this; interrupted and background
  calls record nothing.
- Acceptance ledgers accept `formatVersion: 2`: a record may carry its run's test counts, or
  `"tests": "observed"` to take the run Craft observed on the current tree; only Craft fills
  `source: observed`. A run that executed no test fails its criteria, and undecided current
  evidence reads `unknown`, apart from `gap`; resume lists `unknown` criteria. Format 1
  ledgers are unchanged.
- A passed `task-step` at the verify stage, named or carried over from the task, is refused
  while the test run that decides the current tree failed.
- After compaction or on resume, the restored context also names the `check` and `review`
  standards of the session's scope (its established work and, for a bound task, the task's
  files), so hard rules return with the work, with or without a Craft task. `advise`
  standards come back with routing as before.
- `languages` accepts `rust` and `ruby`; `.rs` and `.rb` files route with those languages.

Project skills:

- `skills.declared` in `.craft/project.json` routes the project's own skills: a skill in
  `.claude/skills`, `.agents/skills` or another host skill folder `replaces` package skills or
  joins routes in its `scope`. Hints show it by its bare name. Where the current host does not
  read the skill's folder, or its `SKILL.md` is missing, the route keeps the package skill and
  says why. `skills.disables` removes package skills from routes. Two declarations replacing
  one package skill are rejected as a conflict.
- A host that does not read the declared skill folder uses a copy with the same folder name
  and skill name in a folder it reads, so one declaration serves Claude Code
  (`.claude/skills/<name>`) and Codex (`.agents/skills/<name>`). `skillSources` names the copy
  the host reads, and the "mirror the skill to" advice names the exact folder.

Hooks:

- Codex edits are seen: an `apply_patch` call names its files only inside the patch, so Codex
  edits got no edit hint, no standard or module check, and did not count toward the session's
  scope. Every file a patch adds, updates, deletes or moves to (up to 32 per patch, as many as
  the session keeps) is now routed and checked, even when the first is outside the project;
  with several files, each finding names its file.
- A `grep` or `rg` that reads another command's output through a pipe without a file operand
  (`copilot --help | grep model`) no longer gets a code-search answer.
- A prompt that mentions a test run, its results or logs ("what with test run?") no longer
  routes to testing-only verification work.
- Every hook output now has a switch in `.craft/project.json`: `routing.testRuns: false` stops
  recording test commands (and the zero-tests notice and resume test status; a declared
  verification pass is then not checked against a run),
  `routing.workerStandards: false` starts host subagents without the delegating standards,
  and `routing.sessionRecords: false` keeps no intent, planning or resume records under
  `.craft/state`. The fully manual policy now shows nothing and keeps no session records; a
  compaction only updates a host context the status line or `craft host-observe` already keeps.
  `craft settings` lists every routing switch with its origin, including `standardChecks`,
  `stopReview` and `debtMarkers`.

Project Intelligence:

- Project Intelligence rows say what they rest on: `basis` `parsed` (a declaration, import,
  section, link or key read from the parse) or `name` (a call, reference or code-span mention
  that only spells the name and may mean another declaration of it). `craft locate` marks name
  rows `[by name]`; a hook answer states the basis of its rows and, for callers, that they are
  not resolved targets.
- The Project Intelligence store writes through a write-ahead log: `project.sqlite-wal` and
  `project.sqlite-shm` sit next to `project.sqlite`, and refreshes no longer sync the disk on
  every commit. A power failure can lose the last commits, which the next refresh extracts
  again. A filesystem that refuses the log keeps the previous journal and full syncs.
- A Project Intelligence refresh that finds no source changed, added or removed writes
  nothing: `project.sqlite` is left untouched and the store `generation` stays the same. A
  refresh stopped before its first change leaves the last complete inventory standing.
- A refresh reuses a source without reading it when the file's metadata matches what it was
  last read with and the file has not changed in the last two seconds; `reusedUnread` counts
  them. The index store is schema 5: an earlier store is discarded and rebuilt by the next
  refresh.

Configuration:

- `.craft/project.json` may carry a `$schema` link for editor completion; `craft` ignores it.
  Every field of the project schema has a description and its default, and
  `docs/PROJECT-CONFIG.md` lists them all.

Guidance:

- Task continuation guidance requires an ownership handoff or explicit reassignment before
  taking over another session's work; stale receipts do not imply its tools have stopped.
- Debugging guidance keeps diagnosis separate from authorization to repair. Existing guidance
  adds risk-based test-case selection, frontend performance investigation and transition limits,
  reliability-measure boundaries, and evidence-based story priorities and success measures.
- Review guidance loads pull-request follow-up details only when needed through a linked reference.
- Testing guidance describes investigation of unexpected behavior as well as failing checks.
  Specification audits and story drafting include examples of conflicting rules, optional
  clarification and useful outcome slices with unresolved decisions.

Upgrading:

- Codex 0.164 and later asks to approve Craft's hooks again after the update (`/hooks`), as
  for every release.
- The Project Intelligence index is rebuilt once on first use (store schema 5).

Known limits:

- A test run is read from the runner's summary in the tool result; output cut before the
  summary, for example by `| tail` or `| grep`, is recorded as `unknown`.
- Restoring standards and test status after compaction is exercised live on Claude Code; on
  Codex it is covered by the hook-payload scenario only.
- Copilot CLI skips repository hooks in an untrusted folder, so the overlay's checks run only
  in a trusted project.

## 0.0.4

Project Intelligence:

- Project Intelligence now reads non-code evidence. `craft locate --mentions <name-or-path>`
  finds the documents that link to a file or name it in a code span, also qualified
  (`craft_engine::Evidence` for `Evidence`). `--decisions <title-word>`
  lists decision records (Markdown under an `adr`/`decisions` directory) with their status as
  written, supersession links resolved; `*` lists all. `--key <dotted.key>` finds where a JSON,
  TOML or YAML key is set, with its value. Lockfiles and configuration files over 64 KiB are
  searched literally instead of indexed.
- Project Intelligence reads TypeScript, Python and Go: `craft locate --declaration`,
  `--callers` (with the enclosing function or method) and `--imports` answer from the index
  for `.ts`, `.tsx`, `.py` and `.go` sources, as for Java and Rust. JavaScript now answers
  `--callers` too. C, C++, C#, PHP and Ruby get declarations and callers by name.
- `craft locate --imports` finds a named import (`import { X } from`, `from m import X`) and
  matches a module by its trailing path or module segments, so `utils/buffer`, `Gson` or
  `_urlparse` find `../utils/buffer.js`, `com.google.gson.Gson` and `._urlparse`.
- A source with a syntax error is indexed outside the error instead of skipped, and reported
  as `partial` (`partialSources` in status); it is still searched literally beside the index.
  A source that cannot be read still fails.
- JavaScript declaration kinds name what was declared: `js:declares-function`, `-class`,
  `-method` or `-variable` instead of `js:declares`. Stored indexes are rebuilt once on first
  use.
- `craft locate --term` finds every file `git grep` finds within its bounds: in a Git worktree
  Git preselects the files that contain a term, so large assets, lockfiles and unrelated text
  no longer use up the byte bound, and a binary file never counts against it. Matching files
  whose lines exceed the match bound are listed in `moreFiles`. Structural lookups searching
  unindexed files benefit the same way.
- `craft locate --term` prints matches as compact text; `--json` (or `--verbose`) prints the
  full JSON receipt as before.
- Project Intelligence warms up when a session starts: on macOS and Linux the session-start
  hook starts `craft project-evidence warm` in the background for a Git worktree with evidence
  enabled and returns at once. The first lookup then usually finds a warm index; on a fresh
  clone of this repository, a lookup a few seconds after session start takes about 0.13 s
  instead of about 1.1 s for each of the first two. A lookup waits up to 400 ms for the
  background refresh to release the store. Windows keeps indexing on the first lookup.
  `CRAFT_EVIDENCE_WARM=0` turns the background start off.

Answers in hooks:

- When the agent searches for one literal name itself (Claude `Grep`, or `rg`, `grep` or
  `git grep` in a shell), the after-tool hook adds the name's verified declaration and callers
  to that tool result on Claude, Codex, Cursor, Copilot and Gemini, so no extra lookup turn is needed.
  It answers only with complete coverage of a name declared once; otherwise the search result
  stays as it was. `efficiency.lookup.enabled: false` turns it off.
- A prompt that asks where a configuration key is set, which documents mention a name, or about
  decision records gets the verified answer in the prompt hook, whatever intent it routes to.
  A decision answer leaves out records under test or fixture directories and says how many.
- A prompt that asks where a name is used gets no declaration answer, even when it mentions the
  declaration ("which files use `AdrSlug`, apart from the file that declares it?"). Before, the
  hook answered with the declaring file, the one the question excluded.
- A lookup prompt that Project Intelligence cannot answer with verified rows gets no routing
  hint. Before, the hint named a `craft locate` command, and models that followed it spent one
  or two turns more than a plain search. Answered lookups still carry their rows and the command.

Routing:

- A change request ("fix…", "implement…") no longer gets a prompt hint naming skills unless a
  task is bound; the first edit's hint still names them. A one-line fix took 1.76 times the
  tokens of the same fix without Craft because the model read every named skill first.
- Routing hints leave out empty fields and show the task identity only once a task is bound
  (the session line already names the session), and a hint that reads the same as the last one
  is not sent again, for example on an edit of a second file of the same kind. Over a typical
  prompt-and-edit session, hook context drops by about a third on Claude, Codex and Gemini.
- Prompt routing stays silent on questions that need no project work: an HTTP or exit
  "status code" question is no longer read as a progress question, and an instruction that
  only says where the answer goes ("Write only the number to `ANSWER.md`") no longer turns a
  question into a code change.
- Prompt routing: progress questions about ongoing work ("Where are we with the invoice
  export?", "How is the migration going?") get a status hint instead of a code lookup;
  reports of a failing check ("The test is failing again", "CI is red") and "how is X
  validated?" questions get a diagnosis (investigate) hint instead of none.
- `routing.promptHints: false` turns prompt routing hints off; the request still sets the
  session's intent. `efficiency.lookup.enabled: false` now also turns prompt answers off, not
  only answers on searches.
- `craft settings` reports `features`: whether Project Intelligence, the background index
  warm-up and telemetry are on, and where each value came from.
- Telemetry records the `story`, `research` and `explore` intents of a routed request; they
  were dropped as unknown before.

Sessions and tasks:

- `craft task-decide` records a decision on the bound task: what, why, rejected alternatives
  and whether the user or the agent made it. `--supersedes` replaces an earlier one. Current
  decisions are shown when the task resumes.
- After compaction, and when a task is adopted in a new session, the model gets a short resume
  of the bound task (goal, done, state or open result, files, next step, whether source
  changed, decisions and latest steps, at most 4 KiB) instead of checkpoint data. Fingerprints
  stay available through `craft checkpoint-read`.
- Cursor, Copilot and Gemini now resume a bound task after compaction, at the next event that
  can show context: the next tool result on Cursor and Copilot, the next prompt on Gemini.
- With `checkpoint.enabled: false`, the session identity line is no longer shown at session
  start and after compaction, so a fully manual policy shows the model nothing.

Hosts:

- On Copilot, a tool call Craft does not deny now gets no hook output, so Copilot's own
  permission flow decides. Before, Craft answered `permissionDecision: "allow"` for every such
  call. Cursor still gets `permission: "allow"`: it blocks a call when that field is missing,
  and it does not let a hook's `allow` override its own approvals.
- Copilot now gets Craft context after a tool runs: answers on the agent's own searches,
  routing hints for edited files and the task resume after compaction.
- JetBrains reports note that Junie CLI has hooks that this export does not register yet.
- INSTALL notes host changes that affect Craft: Claude Code refuses an action when a plugin
  hook cannot answer; Codex 0.164 and later asks to trust Craft's hooks again after every
  update, and Codex 0.150 and later loads no project `AGENTS.md` in an untrusted project;
  Gemini CLI now serves enterprise users only, and Craft has no Antigravity CLI adapter.
- On macOS, a Git query no longer waits for an unrelated process Craft started at the same
  time, so repository evidence stops going missing when several queries run at once.

Guidance:

- Exported skills state the package's permission rule inline ("Craft guidance grants no
  permission: the project's instructions and the user's scope decide") instead of telling the
  agent to read the package `AGENTS.md` first. On Codex, which followed that link, a routed task
  reads up to two fewer files. `AGENTS.md` still ships with each package, and `craft
  context-report` no longer counts it as required guidance (Codex `implement`: 18,107 → 15,577 bytes).
- Codex skills are listed as `<package>:<skill>` (for example `craft-engineering:foundations`)
  instead of repeating the package name (`craft-engineering:craft-engineering-foundations`);
  the skill list Codex sends with every model call shrinks by about 1.1 KB. Routing hints on
  Codex name skills the same way. Hosts with one shared skill folder keep `<package>-<skill>`.
- Installed plugin docs link to shared documentation at the release tag (`vX.Y.Z`) instead of
  the candidate `distribution-next` branch, so stable installs no longer point at candidate files.

Runtime and telemetry:

- `craft` reports the pack version as `binaryVersion` (previously a fixed `0.0.1`).
- Host hooks record a successful `project.loaded` telemetry event once per session and again
  only when the effective settings change, instead of on every hook; failures are still
  recorded each time. `.craft/state/telemetry/settings.json` keeps the digest each recent
  session last recorded, under its telemetry pseudonym.

## 0.0.3

Native runtime:

- One bundled `craft` executable per supported platform (macOS Apple Silicon, Linux x86-64,
  Windows x86-64) runs every hook, command and the status line. Installed packages no longer
  need Node; generated `bin/craft` and `bin\craft.cmd` launchers select the executable.
- Skills and documentation invoke `<package-root>/bin/craft <command>`.
- New commands: `acceptance-view` (QA, product and architecture views of a contract and its
  evidence), `review-followup` (next status of a reviewed GitHub pull request),
  `statusline <host>`, and `project-evidence` as a subcommand.
- Remote OTLP export is posted natively over HTTPS, with certificates verified by the
  operating system.
- Removed: the JavaScript host-control transports (worker, review and compaction phases
  remain as native JSON requests), the optional personal review inbox, and the separate
  `craft-project-evidence` executable in native bundles (use `craft project-evidence`).
- Documentation consolidated: installation, a command reference and one evaluation guide.
- Package manifests name the native hook handler directly (`"handler": "observe"`,
  `"deliver"` or `"review-read-only"`); the one-line `hooks/*.mjs` handler files are gone
  and no longer ship in exports. A handler file path now fails validation.
- Private state layout 4: per-session records move to `sessions/<session-id>/` with fixed
  names (`checkpoint.json`, `task.json`, `activity-*`, `control-*`) and a `manifest.json`;
  shared records are grouped into `telemetry/`, `intelligence/` and `workspaces/`. State of
  earlier versions is neither read nor cleaned: stop older plugins and delete
  `.craft/state/<worktree-id>/`, `.git/craft-state/` and `.capabilities/state/` by hand.
  `state-clean` no longer reports `layout` or `previousShared`. `craft settings` reports
  state `formatVersion` 4.
- Registered hook commands start the bundled executable from the host's own shell; the
  `bin/craft` launcher remains the fallback (for example dash as `/bin/sh`, or a missing
  executable). A routed prompt hook takes about 9–11 ms instead of 25 ms on macOS.
- Fewer and cheaper Git process starts per hook (on macOS the `/usr/bin/git` forwarder is
  skipped when the developer directory is unambiguous) and a size-optimized release build.
- When a package's bundled runtime cannot run, it says so once at session start instead of
  adding "Routing/checkpoint unavailable" to every prompt and tool call.
- Telemetry lock waits are longer, so parallel hooks of the installed packages no longer drop
  events on slow machines.

Routing:

- Prompts are routed by the request they lead with, through a deterministic classifier that
  skips courtesy openers, reads clause by clause and decides create/assess verbs by what they
  are about. Developer, QA, reviewer, product and architect requests all get hints; statements
  and questions about the conversation get none. See `docs/ROUTING.md`.
- Implementation requests select the `craft-delivery:workflow-deliver-change` workflow, which
  carries a supplied story through `craft-delivery:implement-story`. A story request leads with
  `craft-stories:workflow-prepare-stories`; assessing a spec leads with
  `craft-stories:audit-specs` and writing an ADR with `craft-delivery:write-adr`.
  `craft route --artifact <name>` selects an artifact's workflow.
- A prompt's request, not the files written while doing it, decides the intent: output file
  names, others' wants and pasted text decide nothing. The session's intent is recorded in
  `intent.json`; an edit routes `implement` only when no request established another intent,
  once per file, and on one tool hook.
- A change request that also asks for a test routes `implement`, not a testing-only `verify`.
- Hosts that cannot show context for an event (Cursor and Copilot prompts, several before-tool
  hooks) build no route and record no failure.

Project Intelligence:

- Structural lookups: `craft locate --declaration | --callers | --imports | --section |
  --outline` answer from a local, verified index, refreshed within a time budget, with the
  enclosing declaration per row and a literal search over sources the index does not cover.
  Rust, Java, JavaScript (declarations and imports) and Markdown sections are indexed; plain (non-Git) workspace folders and nested
  worktrees are walked; `evidence.exclude` in `.craft/project.json` scopes the inventory.
- On by default; opt out per project with `"evidence": {"enabled": false}` in
  `.craft/project.json`. The `project-evidence` commands still require `--enable`.
- Qualified names (`Type.method`, `Type::method`, `module::fn`, `Type#method`) match their last
  segment instead of reporting a false "absent"; Java method references and Rust functions
  passed as values count as callers. Existing indexes re-extract on the next lookup.
- A prompt that asks who calls one name or where it is declared gets up to ten cited rows in
  its routing hint when the answer is certain, and abstains otherwise. The hint carries a
  ready-to-run `lookup` command, and no longer sends the model through skill and setup files
  first. Prompt-time lookups share one second of index refresh per prompt.
- A bounded literal search that stopped at its limits or skipped files reports
  `complete: false` and is no longer recorded as a failure (`SEARCH_INCOMPLETE` is no longer
  emitted).
- Refreshes report `phasesMs` (inventory, metadata, read, extract, store). The index store is
  schema 4.

Sessions and context:

- `host-setup --host <host> --package <package>` previews display controls, context policy and
  integration gaps; on macOS and Linux `--apply` connects Claude's status line.
  `host-observe` accepts forwarded Claude and Codex usage and compaction observations.
  `permissions --host <host>` previews opt-in inspection-command rules without writing grants.
- A file written while the session plans, such as a requested `PLAN.md`, is recorded as
  planning evidence (path, content hash, revision), also when a shell command wrote it.
  Checkpoint recovery and `craft session` list it; a new session is offered unchanged earlier
  evidence. The text is never parsed and creates no work plan.
- Session states (stale checkpoint, unavailable host observation or model advice, exhausted
  attempt budget) are recorded as states, not failures. Status line refreshes are recorded
  only when the reported state changes, or every ten minutes.
- One `host.hook` record per hook event instead of one per installed package.

Guidance:

- Each package's `AGENTS.md` carries a self-contained first-use notice; `SETUP.md` is read only
  for a setup, hook or usage question.
- The deliver-change workflow is lean for scoped changes; task binding, workers, workspace
  scope, acceptance receipts and action offers move to `craft-delivery/standards/task-runtime.md`
  for multi-step work. Workflow links are rebased in every export.
- `apply-change` and `deliver-change` size verification: focused checks while working, the
  declared full checks once at hand-off, and checks a pre-commit hook or CI owns are reported
  as left to it, not as passed.

Release, evaluation and verification (repository only, not shipped):

- A Harbor engineering eval with fix, callers-lookup, literal-search and planning tasks, model-free
  qualification on pull requests and a manual vanilla vs Craft comparison.
- `npm run eval:audit -- <transcript.jsonl>` prints an engagement card for one real Claude Code
  or Codex session; decision replay checks realistic prompts and session situations.
- Host conformance tests check every hook against its host table; the Installed hosts workflow
  runs each host's registered hook command under that host's shells on Linux, macOS and
  Windows before a release.
- Hyperfine performance suite on all three platforms with history in Bencher.
- A versioned release now promotes its attested `distribution` archive to the stable branch
  as a fast-forward commit; **Promote** can also be run by hand to retry or roll back. 0.0.3
  is the first native stable release.
  Native executables are not code-signed or notarized.

## 0.0.2

First public release, combining the initial 0.0.1 capability set with the release and
observability work delivered for 0.0.2.

Release and observability:

- One canonical pack version, synchronized capability/runtime metadata and versioned bundles.
- Manual GitHub release validation, tags, adapter archives, provenance and SHA-256 checksums.
  Version and changelog changes are reviewed through PRs; release publication does not update main.
- Private structured local telemetry with bounded retention, scoped correlation,
  meaningful operation/child traces and stable failure diagnostics.
- Explicit opt-in, bounded OTLP export with local export/loss diagnostics and no added model calls.
- Standalone lifecycle observations, Codex hook discovery repairs and nonblocking observational hooks.
- Bounded telemetry lock retries, portable contention tests and nested publication-command checks.
- First-use setup guidance and infrastructure/CI engineering guidance.
- Nested consumer telemetry stays outside Git history and does not dirty release checkouts.

Initial capabilities:

- Portable engineering, craft-delivery, craft-review and story-authoring capabilities.
- Selective workflow, practice, language, runtime, framework, layer and provider guidance.
- Deterministic routing, explicit CLI/MCP operation plans, optional checkpoints and
  revision-bound review artifacts.
- Bounded batched lookup, session-scoped service preparation, configurable economical-worker
  selection and compact opt-in edit routing hints.
- Unified session status separating selected guidance, observed context occupancy and pack activity.
- Safe-boundary continuation advice, bounded handoffs, source-bound discovery reuse and
  evidence-based retry budgets/model-profile recommendations without automatic execution.
- Portable JSON engine with explicit application, platform, host, external-integration, CLI
  and tooling boundaries; dependency checks and isolated-engine contract replay.
- Configurable service setup, execution-optimization techniques and independently usable
  commit, push, install, deploy, publish and license workflows.
- Generated Claude, Codex, Cursor, Copilot, Gemini, Gemini extension, JetBrains and
  AGENTS/Agent Skills bundles.
- Optional Node-based personal GitHub review inbox outside default exports.
- Source, export and deterministic behavioral validation, with a GitHub Actions
  check matrix and bundle artifacts. Broader model and native-host verification remains open.
