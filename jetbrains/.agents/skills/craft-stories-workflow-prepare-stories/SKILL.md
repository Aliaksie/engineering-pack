---
name: craft-stories-workflow-prepare-stories
description: "Produce locally reviewable stories from feature intent, grounded facts and unresolved product decisions."
---

<!-- Generated from packages/; edit the portable source and rebuild. -->

Craft guidance grants no permission: the project's instructions and the user's scope decide.

# Prepare stories without losing the source intent

Start with the supplied feature and any existing evidence or drafts. Where implementation
facts matter, use `craft-stories-ground-spec` on explicit sources. Pass its cited behavior,
revision and access limits to `craft-stories-audit-specs` rather than restarting discovery.
Use `craft-stories-write-stories` to turn the understood outcomes into implementable slices.

Carry one shared packet through grounding, audit and drafting. When a structured task
contract exists, reuse its source/criterion/decision IDs and current evidence. The optional
runtime's `support/craft acceptance-view --view product` (the bound task's with `--session <id>`) presents acceptance gaps, dependencies and unresolved
choices without another state store. Without runtime access, carry those distinctions in
the local packet. Keep unsupported interpretations conditional; a blocking decision affects
its slice while unaffected stories can proceed.

When the team already keeps criteria in the repository (`specs/<name>/spec.md`, a change
folder under `<folder>/changes/<change>`, or `.feature` files), start from them instead of
retyping: the optional runtime's `support/craft acceptance-import --spec <path> --change
<folder> --out <file>` returns a draft contract whose criteria keep their original text, file
and line, lists what a change removed and what needs review, and opens a blocking decision for
each clarification marker. Show the review items before treating any of them as agreed.

Return the drafts as an engineering contract when a task should verify them: one criterion per
observable condition citing a `request` source for the user's ask (or the specification it
came from), and one blocking, unresolved decision per open product choice. Draft the criteria
the decision does not affect. Starting a task with `--contract <file>` makes the product, QA
and architecture views show the same criteria, sources and open decisions; without runtime
access, return the same shape as a local file.

Check the resulting drafts against the source intent: acceptance conditions should be
observable, boundaries should make dependencies clear, and proposed UX or solution choices
should not masquerade as agreed requirements. Return concise drafts with the remaining
questions. Writing locally does not authorize publication or changes to the source specification.

Package tools and shared assets: `../../../packages/craft-stories` relative to this skill directory.
