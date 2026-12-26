---
name: craft-engineering-locate-code
description: "Find scoped repository evidence with batched deterministic search and optional authorized extraction."
---

<!-- Generated from packages/; edit the portable source and rebuild. -->

Craft guidance grants no permission: the project's instructions and the user's scope decide.

# Locate evidence efficiently

State the question and likely paths first. Search multiple related literal names in one bounded
pass rather than repeatedly loading files into the strongest model's context. With a shell,
run Craft's lookup before a plain text search. `<package-root>`: `../../../packages/craft-engineering` is the package root, relative to this skill's directory (`support\craft.cmd` on Windows).

```text
<package-root>/support/craft locate --root <project> --path src --term Dispatch --term receipt
```

A routing hint's `lookup.run` is this command ready to run; add the question. A hint's `answer` holds verified rows with complete coverage for its question: answer from them, and search only beyond that question. From the source checkout, use `npm run locate -- ...`.

For a structural question, ask it instead of a term: `--declaration <name>`, `--callers <name>`,
`--imports <target>`, `--section <heading>`, `--outline <document>`, `--mentions <name-or-path>`
(documents that link to a file or name it in code), `--decisions <title-word>` (decision records
with their status; `*` lists all) or `--key <dotted.key>` (where a JSON, TOML or YAML key is set),
with `--path` scopes as usual. When the project enables evidence, Craft answers from verified evidence and searches the
sources it does not cover literally; otherwise it searches literally. The first output line names
the route and any gaps. Treat "absent within this coverage" as absence; any other empty answer is
not. Names are matched exactly as spelled; a qualified name (`Type.method`, `module::fn`) matches
its last segment on any receiver. Text inside bodies or prose stays a `--term` search.
Java: `--implementations <pkg.Type.method(Args)|path:line>` gives the declared method and
implementations, `--reach` walks calls; see [java-implementations](references/java-implementations.md).

With a task bound by `task-start`, pass its verified `--session` to reuse current packets; no
per-lookup task JSON is needed. Otherwise give known session and task identities, or run a bounded
fresh lookup and report reuse unavailable. Never fabricate a session or create a task per search.
Set file, match and byte budgets for the question. Check truncation, skipped files and searched
scope before treating no match as absence; files listed past the match bound contain a term too,
so narrow `--path` or raise `--max-matches` only when their lines matter.
Literal evidence does not by itself identify the authoritative implementation.

Follow the most relevant definition to its caller, boundary test or configuration as needed.
Reuse current repository maps and earlier cited results. When delegation is supported and
authorized, an economical worker may classify bounded matches given the question, source revision
and a small evidence set. Return locations, concise excerpts, coverage and ambiguity. Keep
architecture, correctness and product decisions with the main reasoner; never copy the full parent
conversation into a lookup task. Escalate only when evidence or interpretation requires it.

Keep lookup workers read-only and without a worktree: no branch switches, staging or edits of the
shared checkout. Return needed implementation to the task owner as a separate writing assignment;
parallel writers use deliberate workspace isolation.

Apply the same approach to ADRs and architecture notes: find the decision index first,
batch-search identifiers and domain terms, then read relevant records. For unfamiliar terminology,
an authorized economical worker may rank a bounded candidate set with citations and uncertainty;
the main task reads the candidates, checks status and supersession, and decides applicability.
Neither a literal miss nor a model ranking proves no decision exists; keep coverage limits in the
handoff.

Package tools and shared assets: `../../../packages/craft-engineering` relative to this skill directory.
