# Prepare a sprint demo

Start with the change to demonstrate, the audience and the decision or feedback needed. Accept a change reference or a Craft handoff as the starting point. Lead with one shared outcome, then give each question the audience must answer the evidence it needs. For a narrow audience, keep the same opening and close and focus the middle on its question. Ask only for scope or a decision that cannot be inferred and would change the deck.

| Question | Show | Evidence to bring |
| --- | --- | --- |
| What changed? | Walk through the changed behavior and the relevant code or interface. Name the follow-up owner. | Revision-bound diff, contract and a reproducible demo step. |
| Does it work? | Show which acceptance scenario ran, its observed result and remaining coverage. | Test run, tested revision and environment, result and open cases. |
| Can it run safely? | Show where the change can run, how to observe it and how to recover. | Pipeline or deployment record, health signals and rollback evidence or an open rehearsal. |
| Does the design hold? | Explain the affected boundary, the trade-off and the decision needed. | ADR or design decision, contract and the implementation evidence that confirms its scope. |

## Use the Craft handoff

Read the delivery, verification or architecture handoff already supplied or linked in the request, including its scope, revision, completed checks, open items and owners. Treat the presenter as a contributor. Use the requested audience to choose the slides. Follow only the relevant references and check that evidence applies to the demo revision and environment. If the handoff is absent, use the change links or local evidence supplied for the task. Record unavailable checks as open and carry the owner forward when one is known.

## Keep evidence reusable

Keep a short evidence record such as [the example](sprint-demo-example/evidence.md) beside `deck.json`. Give each observation a stable ID and record its source locator, revision or run, environment when relevant, observed result and any limit. Use a durable link or a repository-relative path with a specific section. Keep chart CSVs with the spec and record their source, units and selection in the evidence record. Reuse these records across audience variants. Update each dependent slide when the evidence changes.

Write a common opening, one live walkthrough with the expected visible result, then the findings the audience needs and a closing ask with an owner. Put evidence IDs and locators in each slide's `sources`. Use speaker notes for demo steps, presenter handoffs, and a fallback observation if the live demo fails. Keep tested, planned and unknown work distinct in the slide copy. Check that the generated preview and PowerPoint notes reflect the same evidence and next step.

The [buildable example](sprint-demo-example/deck.json) uses a fictional shipment-status change. Its included evidence record supports the claims and leaves rollout approval open.
