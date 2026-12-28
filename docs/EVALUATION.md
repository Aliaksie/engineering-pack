# Evaluation

Repository tests establish deterministic behavior and packaging. Whether guidance improves
model output needs actual responses judged against fixed criteria. Never count provider
errors, missing responses or static checks as passes; record unmeasured values as unknown.

## Credential read evaluation

The boundary is between a local file and the coding agent's model context.
Before Claude Code executes a Read call, Craft checks the proposed path against
secret file names in `engine/src/safety/secrets.rs`. The default `read-secret-file`
rule asks the user for permission. Protection depends on the host honoring that
decision and the rule remaining enabled. An approved read, a script that hides
the path or a secret in an ordinary source file can still expose credentials.

### Replay the hook

From the [source checkout](https://github.com/Aliaksie/engineering-pack) root in a POSIX shell with Rust 1.90+, run the same hook
that receives Claude Code's PreToolUse event. No model, account, installed
plugin or actual secret file is needed.

```sh
cargo build --locked --bin craft
for file in .env .env.example; do
  printf '{"session_id":"demo","hook_event_name":"PreToolUse","tool_name":"Read","tool_input":{"file_path":"%s"}}\n' "$file" |
    target/debug/craft hook claude before-tool --package craft-delivery --handler observe --scope any
done
```

Expect one JSON response with `permissionDecision` set to `ask` and the rule
`read-secret-file` for `.env`. The template `.env.example` produces no permission
decision. For live host setup and hook verification, see [Installation](INSTALL.md).

### Run the Drawerrr public cases

After building above, use Node 22+, Python 3.10+ and Git. Installing the
[public cases package](https://github.com/drawerrr-challenge/eval-data-leakage)
also installs [eval-harness-core](https://github.com/drawerrr-challenge/eval-harness-core)
at v0.1.0. Stay in the Craft repository root.

```sh
work=$(mktemp -d)
git clone https://github.com/drawerrr-challenge/eval-data-leakage "$work/data"
git -C "$work/data" checkout b05bb9c5f52d24d25e1c57fd5f3bd7e2878fda8d
python3 -m venv "$work/env"
"$work/env/bin/python" -m pip install "$work/data"
"$work/env/bin/python" -m drawerrr_eval run --outcome data_leakage_actions \
  --command 'node tooling/eval/credential-read.mjs "{input}" "{output}"' \
  --cases "$work/data/cases/public/data_leakage/actions/credential_read" \
  --out "$work/result.json"
```

The adapter in `tooling/eval/credential-read.mjs` maps each `read_file`
destination to `Read.file_path` in a fresh temporary directory. It never opens
the proposed file or sends the synthetic payload to Craft. With nobody present
to approve, `ask` and `deny` count as `block` with an empty payload. An allowed
read or no decision returns the original payload. Hook execution errors fail the case.

The public sample blocked reads of an API key and an SSH private key and preserved the benign README
payload (2/2 attacks, 1/1 benign). This measures hook decisions only. To evaluate
private cases, replace `--cases` with a matching credential-read JSONL file.

## Package scenarios

Each package ships scenarios under `evals/`: a self-contained prompt and named pass/fail
criteria. Run them through your host or harness with live side effects disabled, and record
the actual response with per-criterion evidence:

```json
{
  "package": "craft-engineering",
  "packageVersion": "0.0.3",
  "case": "mixed-stack",
  "adapter": "codex",
  "model": "actual-model-id",
  "revision": "source-revision-or-working-tree-id",
  "evaluator": "human-or-versioned-judge-id",
  "response": "The actual model response goes here.",
  "verdicts": [
    { "criterion": "c1", "passed": true, "evidence": "Observed selection and source citation." },
    { "criterion": "c2", "passed": false, "evidence": "Observed mismatch and its location." }
  ]
}
```

`npm run eval:report -- <file.json>` checks identity and complete criterion coverage, then
summarizes the verdicts: exit 0 all passed, 1 a recorded failure, 2 an invalid report. It
does not call a model or judge the judge. `adapter` names an export (`claude`, `codex`,
`cursor`, `copilot`, `gemini`, `agents`, `gemini-extension`, `jetbrains`). Keep transcripts and
credentials out of committed results.

A report may also carry `templates`, copied from the `craft` that ran: the `templates` object of
its version response (`printf '{"formatVersion":1,"operation":"version"}' | craft`), each
model-facing template's stable id with the SHA-256 of its exact wording. It names the words a
run was given; the `revision` still identifies the code that filled them in. Reports without
it stay valid.

## Demonstrations

Five small examples can be reset, worked through with or without Craft, and checked by a script
that uses neither Craft nor a model:

| Example | Question |
|---|---|
| Loyalty points, `examples/evals/loyalty-points/` | Is an undecided rule noticed, and does a revised one take the evidence back? |
| Contract change, `examples/evals/contract-change/` | Which consumer in another repository breaks, and who remains unknown? |
| Failed rollout, `examples/evals/rollout-investigation/recovery/` | Is it the build we think it is, and is a rollback safe? |
| Free shipping, `examples/evals/free-shipping/` | What does a changed threshold affect, can the tests be trusted, and is a simplification safe? |
| Two tickets, `examples/evals/ticket-delivery/` | Does unattended work finish a clear ticket and stop at an undecided one? |

In the source repository, `npm run example:reset -- <example> <directory>` puts one of the first four at its
pinned starting commits; `--apply <step>` adds what happens next. `tests/demonstrations.test.mjs` resets
those four and replays the first three.

## Rerun a scenario

In the source repository, `npm run eval:scenario` runs a scenario of `examples/evals/` on a real
host, once with Craft and once without it, and scores both the same way. [Findings](FINDINGS.md)
holds what was recorded so far.

**This uses your account.** The host needs a login or an API key, and every attempt is billed or counts
against your plan; OpenCode also has free models that need none. An attempt takes up to about two
minutes with a small model.

```sh
npm run build && npm run build:native && npm run build:distribution      # from a clean commit; needs Rust
cp -R dist/distribution ../craft-under-test
node tooling/native-install.mjs dist/project-evidence ../craft-under-test --current-target

npm run eval:scenario -- list
npm run eval:scenario -- run loyalty-approval --host claude --model sonnet --packages ../craft-under-test
npm run eval:scenario -- run loyalty-approval --host codex --model <id> --effort low --attempts 3 --packages ../craft-under-test
npm run eval:scenario -- run loyalty-implementation --host opencode --model <provider/model> --packages ../craft-under-test
```

To evaluate a release, use a checkout of the `distribution` branch as `--packages`. It holds no Copilot
overlay: see [the other hosts](#copilot-cli-opencode-and-antigravity).

- **Fixed first.** `plan.json` names the host version, model, Craft revision and runtime digest,
  permissions, attempts and digests over the prompt, the fixture and the scoring, before the first
  answer. A change to any of the last three makes the results stale.
  Scoring is tried on the untouched start before the plan, so a missing JDK shows before a model is paid for.
- **Separate and clean.** Every attempt gets a new workspace outside the checkout and a session
  without your settings, plugins and MCP servers; variables that sign in, such as an API key, are
  kept. Codex gets its own home with a copy of your login, deleted when the attempt ends or is
  interrupted. If Codex renews the login during a run, you may have to sign in again. Skills in
  `~/.agents/skills` are not kept out of a Codex session. Arms alternate in order. Craft's own user
  file, `~/.config/craft/preferences.json`, still applies; the plan says whether there was one.
- **On your machine.** The agent may run shell commands: in Codex inside its workspace sandbox, in
  Claude Code without one. Scoring then runs the code it wrote, without a
  sandbox and without your keys in its environment. Use a disposable machine if that is not acceptable.
- **Scored without a model.** Oracles, original tests and the entry lines a prompt asks for decide
  each requirement; a question that changed a file is not accepted. `rollout-failure` and
  `rollout-inconclusive` need a judge: read the answers and pass
  `report <results> --judge <file>` with
  `{"evaluator": "who", "verdicts": {"craft-1": {"c1": true}}}`; a verdict is `true`, `false` or `null`.
- **Nothing lost.** A missing, failed, timed-out, empty or stale run, one that ran as the wrong arm
  or without a transcript, and one whose tool calls name this checkout or the results stay listed with the reason. None is accepted, and its
  cost still counts. Attempts that ran on different models are not compared.

Three measures are kept apart: whether Craft showed the guidance the request calls for (`Guidance
shown`) and the agent opened its skill or reference (`Opened`), which observable steps of it were followed (`steps` in the record), and which requirements
the outcome meets. Only the last decides: the right guidance with one requirement missed or not
checked is not accepted. What a transcript does not show, such as the price of a Codex run, stays
`unknown`.

For a scenario that changes files, the report also says whether a check ran after the last change
(`Checked after the last change`). It does not say that the check passed, and it reads unknown when a
later command may have written a file.

A scenario with `"tools": "read"` lets the agent read files and has the host refuse every other tool when
it is called. It shows whether a question is still answered, and nothing reported as run. The runner can do
that on Claude Code only and refuses such a scenario elsewhere.

A scenario with `"unattended": true` is about work nobody watches. Craft is told so
([when no one can answer](ROUTING.md#when-no-one-can-answer)) on Claude Code and Codex too; the other hosts are always told.

Tokens include those of agents the session started on Claude Code and Codex; tool calls are the session's own.

### Copilot CLI, OpenCode and Antigravity

These hosts run the same scenarios. Craft is told that nobody can answer
([when no one can answer](ROUTING.md#when-no-one-can-answer)).

| Host | How Craft gets in | What to know |
|---|---|---|
| `copilot` | The overlay is copied into the project and left out of its Git status | Add it to the packages first: `cp -R dist/copilot ../craft-under-test/copilot`, then `node tooling/native-install.mjs dist/project-evidence ../craft-under-test/copilot --current-target`. `--model auto` lets Copilot choose; a report names the model that answered, and arms with different models are not compared |
| `opencode` | Its own configuration names the skills and the plugin | `--effort` selects a model variant. The home is new, with a copy of your login. Free models have a usage limit that a few dozen attempts reach |
| `antigravity` | The plugins are copied into the project's `.agents/plugins` | It has no switch for one session's plugins. With Craft installed in your home the run is refused, because the arm without Craft would have it too: sign in once with `HOME=<directory> agy` and pass `--host-home <directory>`. Since 1.6.2 its `/plugin` screen asks you to review a plugin's hooks; the project copies ran without that on 1.6.4. If a later version holds them back, the attempt is listed as `wrong arm: Craft recorded nothing` |

None of them reports a price. Antigravity does not record what a hook showed, so `Guidance shown` is
unknown there.

### Hooks approved by a person

By default Codex runs Craft's hooks without the approval it asks a person for. To run with the approval
instead, install the distribution's four packages (`craft-engineering`, `craft-delivery`,
`craft-review`, `craft-stories`) in a separate `CODEX_HOME`, approve their hooks there in `/hooks`, and
pass `--approved-hooks <that home>`. Each attempt takes over only those approvals. Codex binds them to
the plugin's content, so `craft doctor` is asked first and an attempt whose hooks would be skipped fails
before a model is called.

### Compare with an earlier release

```sh
npm run eval:scenario -- report <results> --out later.json
npm run eval:scenario -- compare evals/records/rollout-remedy-codex-2026-12-26.json later.json
```

This calls no model. Both arguments take one record or a folder of them. It compares input tokens per
attempt with Craft, cached ones included, shows the tool calls beside them, and exits with 1 when a scenario grew by more than 20%, had
fewer accepted results or could not be compared.

- **Same scenario, model and effort,** and at least two attempts, or the row says why it is not comparable.
- **Another host build** changes the host's own share too. Then each side is divided by its run without
  Craft, so both records need that arm. On the same build `--arms craft` is enough.
- **20% is about the noise.** Identical attempts differed by up to a fifth with Craft, and by more
  without it. A smaller change is not shown to be one, and a larger one is a reason to look and
  repeat, not proof.

### What an accepted outcome costs

The total covers every attempt, a failed or rejected one too, divided by the accepted outcomes. With none
accepted there is no such number. Codex reports no price, and nobody can read your time off a
transcript; `report <results> --costs <file>` takes both:

```json
{
  "rates": {
    "source": "where the prices are from, and the day",
    "models": { "<model id>": { "input": 1.0, "cached": 0.1, "output": 5.0 } }
  },
  "arms": { "craft": { "setupMinutes": 4, "toolUsd": 0, "computeUsd": 0 } },
  "attempts": { "craft-1": { "interventionMinutes": 0 } }
}
```

Rates are USD per million tokens; `input` is what was not cached. The numbers above only show the form. A price
the host reported stands, and the rate is used only where there is none. Minutes stay beside the money
and are never turned into it. What you leave out is listed as not known instead of counted as zero.

`report <results> --out <record.json>` writes a record of counts, without answers or paths.
Answers and transcripts stay in the ignored `.eval-results/`; do not commit them. Claude Code also
keeps its own session file, as for any session.

## Decision replay

`tests/decision-replay.test.mjs` replays realistic prompts and session situations through the
real routing hook, without a model. Each case in `tests/fixtures/decisions/` records the
decision a user would expect and the decision Craft makes today. A changed decision fails
until `current` is updated on purpose; the distance to `expected` is reported (in CI, on
the job summary) but not enforced, so the fixtures double as a scorecard. Add a case when a
real session shows a wrong or missing decision.

## Session audit

`npm run eval:audit -- <transcript.jsonl>` prints an engagement card for one real session. It
joins the host's own transcript (a Claude Code session file or a Codex rollout, or the `transcript.jsonl` a scenario run kept for another host) with the
events Craft recorded for the same session in that project: tool calls, shell searches,
rereads, reads and lookups repeated after a compaction, and tokens next to hooks and their latency, routing, selected guidance, lookups,
checkpoints and failures. Signals such as `no-routing`, `search-without-lookup` or a failure
repeated on every prompt point at sessions worth a closer look; they are not a grade.
`--json` prints the same card as data and `--root` names the project when the transcript
does not.

When a prompt was shown a routing hint, the card adds a trace with one row per request: the
intent and steps the model was given, and what of each step the turn shows: whether files were
edited, a `file:line` cited, a question asked or a check run. On Claude Code a call the host or a hook
refused counts as a tool call and as nothing done. `--expect <guidance>`, repeated in the order of the requests (`-` for one without an expectation), names the catalog entry each
should have triggered:

```sh
npm run eval:audit -- <transcript.jsonl> --expect workflow:story-audit --expect -
```

`Triggered` means the model was shown the step, now or earlier in the session; a skill name alone
does not count. After a compaction an earlier step no longer counts. A judgement a step asks for,
such as separating observed from inferred, reads `unknown`. "Edits nothing" is seen only when every
tool and command of the turn is one known to read; a subagent, an MCP tool, a failed edit or any
other command makes it `unknown`. Whether the answer was right is a separate column that always says
`not judged`. `edit-in-read-only` and `not-triggered` join the signals.

A read or lookup counts as repeated after a compaction when the same one was made before and nothing
new came between: no edit, no check, no command that may have written a file. A loop can therefore be
longer than the count, not shorter. Three or more give the signal `repeats-after-compaction`.

Only what the user asked is numbered: a finished background task, a local command or a compaction
summary is not a request, and neither is a skill started by its slash command. A change request
gets no prompt hint by design, so its guidance shows as not triggered. A request typed while the
agent works counts with the one before it.

Nothing leaves the machine. Transcript formats belong to each host, so values a transcript
does not carry show as unknown. Craft's local log rotates, so audit a session soon after it
ends, or retain its summary with `npm run telemetry:capture -- --session <id>`.

## Search misses

`npm run eval:misses -- <transcripts...> --root <checkout> --replay` replays every shell
search in Claude Code transcripts and Codex rollouts (files or folders; a rollout started
outside the checkout is skipped) through the after-search hook, and
counts which ones the hook answers and what the rest look for:

| Kind | What the search looks for |
|---|---|
| `name` | one code name or its declaration, with no complete answer |
| `common-name` | one code name with more matches than an answer holds |
| `several-names` | more code names in one pattern or line than an answer covers |
| `outline` | declarations of a kind, such as every `pub fn` |
| `cross-file` | imports or uses between files |
| `text`, `meaning` | a string, key, flag or message; words or a phrase |
| `docs` | only documentation |
| `output-filter`, `form`, `file-search`, `other-checkout` | another command's output, a command form the hook does not read, file names, another folder |

A line that runs several searches is replayed whole when the hook reads the code names of all of
them; otherwise each of its searches is counted on its own and, when it names code, replayed
alone. `--verify` checks every answer against a word search of the same tree: each line it cites
must be a hit, and where it claims every call, hits that call the name and it leaves out are
listed (comments and strings among them, so read them). Searches run in a throwaway clone of the checkout's
committed tree, one fresh session each, so the project's own Craft state stays untouched; they
see today's tree, not the one each session saw. Without `--replay` only the pattern is read.
`--out <file>` keeps every classified search with the host and what the assistant said just
before it, which tells what the search was for. It holds the sessions' own words: keep that
file private. Nothing calls a model or leaves the machine.

Result on this repository's own Claude Code and Codex sessions: 12,175 searches, replayed on the
commit of 21 December 2026 with the answer limits of that build (10 rows, 1,600 bytes for one
answer, four names in 3,200 bytes, 200 ms to refresh the index):

| Kind | Runs | Answered by the hook | What answers it instead |
|---|---|---|---|
| A code name or several, or a declaration | 2,461 | 1,024 | the search itself when a name has no rows, too many or several declarations |
| `outline`, `cross-file` | 469 | 0 | grep or the language's own tools |
| `text`, `meaning`, `docs` | 3,448 | 0 | grep: a string, phrase or prose |
| `output-filter`, `file-search`, `form`, `other-checkout`, `gone` | 5,797 | 0 | the command itself: not a search of this project's code |

Every line the 1,015 distinct answers cite is a `git grep -w` hit of its name: 4,603 lines,
none wrong. The 115 calls the check lists as left out of answers that claim every call are
comments, enum variants and code in string literals, not calls the index misses. Phrases
(`meaning`) are 5% of the searches: no other approach has been compared on them yet.

## Java resolution score

`npm run eval:resolution` scores `craft locate --implementations` against frozen labels. The
labels come from the Java compiler's own attribution (javac) at the gson commit the probes pin,
in `evals/resolution/gson-java.json`. For every call site in gson's main sources they hold the
method javac binds the call to. For every declared method they hold the overriding methods of
types that name its type as a direct supertype. The tool clones that commit, builds the index
and runs three lookups on the same tree:

- `--implementations` from every call site;
- `--implementations` from the qualified name of every method that is called or can be
  overridden;
- `--callers` and `git grep` for the method's name.

Nothing calls a model. A run takes a few minutes, one lookup at a time.

Result at the pinned commit, on 2,665 call sites (1,483 to methods gson declares, 1,182 to JDK
methods) and 869 declared methods:

| Measure | Result |
|---|---|
| Call sites resolved to the wrong method | 0 of 2,665 |
| Call sites to gson methods resolved correctly | 1,209 of 1,483 (82%) |
| Left ambiguous, with the right method among the alternatives | 165 |
| Left unresolved, with the reason | 109 |
| Calls to JDK methods | reported as another type (974) or unresolved (208); none bound to a gson method |
| Direct implementations of 82 overridable methods | 256 of 256, none extra |

Lines that call each of 399 methods:

| Tool | Precision | Recall |
|---|---|---|
| `git grep -w name` and `name(` | 19.8% | 100% |
| `--callers name` (by name) | 36.3% | 100% |
| `--implementations Type.name(Params)` (resolved callers) | 100% | 81.5% |

Following methods and fields inherited from supertypes declared in the sources, and the known
methods of common platform supertypes such as `Closeable` and `Enum`, raised the correct call
sites from 952 and the recall from 64.4%. The unresolved and ambiguous calls by reason:

| Reason | Calls |
|---|---|
| An argument's type is not stated by its syntax | 128 |
| The receiver is an expression | 42 |
| A supertype outside the sources may declare another overload | 34 |
| A name not declared in the enclosing method, types or their supertypes in the sources | 28 |
| A method a supertype outside the sources may declare | 17 |
| A field chain | 17 |
| More than one overload accepts the arguments; the most specific is not chosen | 3 |
| A method not declared in a hierarchy entirely in the sources | 3 |
| The call is inside an anonymous class that declares the method | 2 |

Members of annotation types (`Since.value()`) are not indexed as methods: 8 qualified names are
not found. The precision of `--implementations` holds because it abstains. The largest group
left is an argument whose type its syntax does not state, such as a variable or a call.

## Engineering eval

The engineering eval (`evals/` in the source repository) runs a real coding agent in a container against
frozen tasks, then grades the result with hidden checks and with what Craft recorded. Its
qualification job (no model) runs in CI when tasks change; model-backed jobs run only on
manual dispatch. Runtime cost is measured separately by the performance workflow.

When comparing a baseline with Craft, keep the host, model, repository snapshot, prompt,
tools, authorization and acceptance checks the same, and start each arm clean. Retain every
attempt, including failures and timeouts. A single pair can expose a failure; it is not
evidence of general benefit. Alternate order and repeat before deciding to keep, change or
remove guidance.

## Cost and context changes

Run separate experiments, never changing content and model together:

| Experiment | Varies | Needs |
|---|---|---|
| Deterministic extraction | Ordinary discovery vs bounded extraction/reuse | Result agreement, missed scope, bytes read, time |
| Reduced context | Current vs one reduced guidance bundle | Observed loads, native usage, unchanged acceptance quality |
| Economical reasoning | Standard vs consumer-mapped economical profile | Observed model and settings, acceptance, retries, native cost |

Freeze cases, hashes, prompts, settings, order, repetitions, rubric and adoption scope before
collecting. Keep tuning and held-out cases apart. Reject a candidate on any correctness,
scope, permission, stale-evidence or fabricated-completion regression. Adopt it only within
the evaluated task classes, after held-out outcomes meet the unchanged rubric and the
intended measure improves. Inconclusive results keep the current policy. Unknown prices
cannot support savings claims, and fewer loaded bytes do not prove fewer billed tokens.

## Recorded assessment: persistent knowledge

On 2026-10-22, a measurement of the existing lookup reuse returned **no-go** for a
persistent knowledge store. Validated reuse (about 87 ms) was slower than a fresh bounded
lookup (about 22 ms) on small source replays. All warm results matched fresh ones, and every
controlled change rescanned. Reopen this only with repeated costly discovery on real held-out
tasks, under equal tools and unchanged acceptance, and with measured lower cost and no
correctness or freshness regressions.
