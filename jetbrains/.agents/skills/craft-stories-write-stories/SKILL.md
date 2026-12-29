---
name: craft-stories-write-stories
description: "Draft concise user-outcome stories with grounded, testable acceptance conditions."
---

<!-- Generated from packages/; edit the portable source and rebuild. -->

Craft guidance grants no permission: the project's instructions and the user's scope decide.

# Turn a feature into useful slices

Use the supplied feature intent, applicable project policy and current grounding/audit evidence.
Distinguish the actor's problem from a proposed screen, API or technical implementation.
Preserve explicit solution constraints; treat illustrative solutions as proposals rather than
inventing research or requirements to justify them.

Slice work around an independently useful outcome instead of separate UI, service and database
tasks. State the actor and desired result, then the observable acceptance conditions. Add a
boundary, dependency or verification note only when it prevents a consequential misunderstanding.
Avoid repeating the same requirement under several headings.

When ordering slices, use supplied user value, risk and real dependencies; label an inferred
priority as a proposal. Separate acceptance of a slice from evidence that it achieves the
intended product benefit. If a success measure is requested, identify its observation and
baseline where known; do not invent adoption percentages or treat a shipped feature as proof
of improved outcomes.

For example, “manage appointments” may include viewing a booking, rescheduling it and
cancelling it. If those outcomes are in the supplied scope and useful separately, draft
separate slices with observable criteria rather than UI, API and database stories. For a
viewing slice, a criterion might be “the customer can see the confirmed date and time of
their booking.” If cancellation eligibility is unresolved, keep it an open decision on that
slice; do not invent a deadline or block the independent viewing slice. Preserve any real
shared dependency instead of claiming the slices can always be delivered independently.

When a story replaces an existing implementation, state what current callers rely on as
criteria and list each intended behavior change separately. An unlisted difference is then
visibly a regression or an open decision rather than an implementer's judgment.

Carry confirmed requirements, assumptions and open choices distinctly. An assumed behavior
must remain conditional where it appears in the criteria. Ask about a decision that prevents a
usable story; continue unaffected slices with visible, bounded assumptions. Do not invent
architecture or dependencies from an unsupported implementation guess.

For interactive outcomes, consider the states and transitions the user actually encounters:
loading or pending work, empty results, errors, permissions and recovery where relevant.
Include meaningful accessibility, feedback/microcopy and responsive behavior when established
by the request or policy. Additional UX choices remain proposals until agreed, not hidden
acceptance requirements.

Reuse stable source and criterion IDs from the shared packet across drafts and handoffs.
Proposed criteria stay visibly proposed until accepted; do not silently add them to an active
contract. Keep declared dependencies, observed coupling and inference distinct by citation.
Acceptance coverage describes supplied evidence, not a delivery forecast or source completeness.
Batch missing factual searches; an authorized
economical worker can extract cited facts from bounded inputs, while product scope and acceptance
judgment stay with the main reasoner. Refresh evidence affected by changed sources or scope.

When verification follows, the drafts take the engineering contract shape: criteria with
stable IDs citing their source, and each open product choice as a blocking, unresolved
decision. Criteria imported from a specification keep its wording and their file and line.

Return local drafts or write to the requested location. Keep source specifications intact and
leave tracker publication or transitions to a separately authorized action. No particular
tracker, template system or UI stack is required.

Package tools and shared assets: `../../../packages/craft-stories` relative to this skill directory.
