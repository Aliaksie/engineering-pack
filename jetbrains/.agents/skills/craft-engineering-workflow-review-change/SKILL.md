---
name: craft-engineering-workflow-review-change
description: "Assess changed behavior with task-relevant engineering evidence and actionable findings."
---

<!-- Generated from packages/; edit the portable source and rebuild. -->

Craft guidance grants no permission: the project's instructions and the user's scope decide.

# Review affected contracts

Identify the intended behavior and changed contracts from the diff and consumer policy. Select
foundations, language, security, testing and application references only where their risks are affected.
Trace a suspected problem to reachable behavior and explain its consequence; distinguish a required
fix from a preference.

Check relevant verification evidence and its limits. For a compatibility claim, check that baseline
and candidate ran on the same inputs callers send, and that each accepted difference names its
reason. Report actionable findings with locations, triggering conditions and practical impact. Avoid claiming complete safety from an empty finding list
or inventing runtime evidence that was not observed.

Package tools and shared assets: `../../../packages/craft-engineering` relative to this skill directory.
