---
name: craft-delivery-plan-change
description: "Turn a substantial requested change into executable steps with acceptance and verification evidence."
---

<!-- Generated from packages/; edit the portable source and rebuild. -->

Craft guidance grants no permission: the project's instructions and the user's scope decide.

# Make the next change executable

A useful plan lets another implementer start without repeating the investigation. Begin with
the requested outcome and the decisions that still affect behavior. Reuse accepted plans and
current evidence.

Inspect applicable instructions, the relevant implementation and real check commands.
Use `craft-delivery-inspect-architecture` for an unresolved boundary. When work crosses
repositories, carry forward supplied ownership of facts, generation, dependencies, tests, CI
and outputs; inspect only gaps. A data-only consumer stays data-only when a separate engine
owns execution; unknown ownership is a decision gap, not permission to vendor that engine.
Revisit ownership when later sources change scope; ordinary local work needs no architecture stage.

Settle open decisions with the user before writing the plan:

- Ask only what the code, the ticket and project rules cannot answer, when the answer changes
  scope, behavior or something hard to undo. State other assumptions in the plan. No question
  is the normal case.
- Ask at most three questions a round, each with a recommended answer, through the host's
  question tool where it has one. A second round is only for a decision an answer opened.
- Keep each answer in the plan's `decisions` (`{"id", "text"}`, the text naming who decided), and
  say what the answers changed when presenting the plan.
- Where no one can answer, take the reversible option and record it as yours.

For substantial work, identify the next unknown, independent evidence requests, dependencies,
execution owner and acceptance in the existing task record. Use bounded deterministic lookup
for known symbols, exact text and metadata; inspect coverage and truncation. Stage dependent
questions after their inputs. A permitted economical worker may interpret a narrow inventory; keep ambiguous ownership,
architecture and sensitive trust decisions with the main reasoner or a configured strong
profile, with no failed cheap attempt first.
Use `craft-engineering-foundations` for model choice, bounded returns, evidence reuse and
continuation. Recheck affected sources after edits. Tiny or tightly coupled work needs one owner.

Write only the detail needed for execution:

- State the observable success conditions and explicit exclusions from the request.
- Describe the approach and any alternative whose trade-off could change that choice.
- Start the implementation sequence with inspecting branch/index/worktree and relevant existing
  changes, then establishing a safe boundary under consumer branching/workspace policy and
  repository protection. Preserve unrelated work; select a task branch/worktree when policy
  or isolation needs it. Planning-only scope describes this without changing Git state.
  Add no repository hooks for it.
- Order the remaining implementation steps around actual dependencies; name likely paths
  and owners.
- Attach verification to outcomes, including material rejection, failure and recovery cases.
  Separate structural validity from user-facing usefulness using the artifact's actual criteria.
- Select security/testing guidance for affected concerns, such as confidential-data egress,
  renderer escaping or provider failures; reuse current selections. Carry the approach and
  checkpoint boundary into delivery.
- Identify blockers and the decision that removes each.
- For a replacement claimed compatible, name the baseline and the caller-visible surface.

When parallel work is worthwhile and authorized, separate independent assignments by outcome
and owned paths, name their dependencies and integration owner, and isolate concurrent writers.
Keep overlapping changes sequential. Plan coherent review/rollback boundaries; commit strategy
follows consumer policy and existing authorization, including one final commit or no autonomous
commits, not the worker count. Use the engineering Git/context references for
worktree and handoff details.

For persisted data or public interfaces, account for old and new consumers during transition,
change ordering and the limits of recovery; undoing a code edit does not reverse an external
effect. Use `craft-delivery-write-adr` only for rationale that needs a maintained record.

Keep the plan internal by default. With the bundled runtime, Craft's work plan (`plan-create`)
is the store: when Craft's ticket intake names a plan for the work, record the plan there with its
tasks, show it to the user and follow the approval step it gives. Otherwise use an existing
private task/checkpoint store or the conversation. Sessions claim the work plan's tasks; child tasks carry their owned `scope.paths`, acceptance or `contract` and
expected `returns`. Track scope, acceptance, decisions, completed/remaining units, checks and commit IDs in
one compact record. Use a requested file location when supplied; a checkout-local `.plan/`
requires verified exclusion from version control, or use storage outside the checkout.
Do not change shared ignore policy merely to store a plan. Internal notes are not repository
deliverables: never stage them or reference their paths, task IDs or checklists from shipped
code, tests, comments, docs or commit messages; express rationale in domain terms. Only an
explicit request to version a plan makes it a repository artifact; a local path does not.
Do not create per-step reports or duplicate code explanations.
If the request authorizes implementation, proceed with `craft-delivery-apply-change` once
its dependencies are understood. A planning-only request ends with a reviewable plan.

Package tools and shared assets: `../../../packages/craft-delivery` relative to this skill directory.
