---
name: craft-engineering-workflow-investigate-rollout
description: "Investigate errors or failing checks after a release, deploy or rollout from the evidence available, and answer whether to roll back."
---

<!-- Generated from packages/; edit the portable source and rebuild. -->

Craft guidance grants no permission: the project's instructions and the user's scope decide.

# Investigate a failing rollout before deciding on rollback

A failing check, rising errors and a recent release can look causally linked when the evidence
is incomplete. A rollback or hotfix made before the cause is known can destroy the observation
that would have explained it, or break stored data that the new version already wrote.
Investigate first; the operator decides.

## Start from the evidence

Work from what the user supplied (release diff, pipeline output, error counts, logs,
dashboards) and from read-only sources the user has already authorized. List each source
with where it came from and the time it covers. Ask for a missing source only when it could
change the recommendation, and continue with the rest.

Keep these separate in everything you write:

- **Observed**: a value read from a named source at a stated time, quoted or summarized
  without changing it.
- **Inferred**: what the observations suggest, with the observations it rests on.
- **Unknown**: what no available source shows, including a baseline, a time range or a
  signal that is not collected.

## Build the timeline

Put the release steps (build, each stage or percentage, configuration and flag changes,
migrations) and the signal changes on one timeline with their sources. Mark where the times
come from: clocks, time zones and aggregation windows can shift a signal by minutes. Look
for other changes in the same window: dependency or platform incidents, traffic shifts,
scheduled jobs, another team's deploy, certificate or credential expiry.

## Find the affected scope

Compare where the new version runs with where it does not: version, stage, region, host,
tenant, endpoint, client version. Errors limited to new-version instances point at the
release; errors on both point elsewhere or at shared state the release changed. Check that
the comparison is fair: a canary that took a different share of traffic, or a region with a
different mix of requests, can look worse without a defect.

## Weigh explanations

Name two to four explanations that fit the timeline: the release's code, its configuration
or flags, a migration, a coincident external change, a pre-existing problem made visible, or
a change in the telemetry itself (new error classification, sampling, a dashboard query).
For each, say which observation supports it and which would rule it out. Use the
testing-engineering systematic-debugging reference for discriminating observations and the
backend-engineering observability-logging reference when the signals themselves are in
question.

Recommend the next check that best separates the leading explanations, is read-only or
already authorized, and is quick. Say what each result would mean for the decision.

```text
Errors rose at 14:05; stage 2 (25%) finished at 14:02. Payment-provider status shows a
degradation from 13:50.
Next check: error rate on old-version instances since 13:30.
Old instances also rose: the provider explains it; rolling back changes nothing.
Only new instances rose: the release is the lead; check rollback preconditions.
```

## When the evidence is inconclusive

Without a baseline, a pre-release comparison or a needed signal, say so: name what is
missing, what it would decide and who or what could supply it. Do not fill the gap with a
plausible story or present the leading explanation as the cause. An inconclusive result
still gives the operator the safest next step and the observation that would change it.

## Rollback preconditions

Before recommending a rollback, check whether it is safe, using the foundations
infrastructure reference:

- **Data compatibility**: migrations already applied, records or messages written in a new
  format, caches and queues the previous version must read. A code rollback does not undo
  stored-data changes or external effects (emails sent, payments taken, events published).
- **Artifact and configuration**: the previous artifact is still available and its
  configuration, secrets and flags are compatible with the current environment.
- **Partial state**: which stages or regions run which version; whether rolling back one
  stage leaves mixed versions sharing state.
- **Alternatives**: a flag off, a paused rollout or a forward fix may reduce impact with less
  risk; say what each leaves unresolved.

## Authority

Investigation grants no production access beyond what the user authorized. Deploy, rollback,
pausing a rollout, changing flags, restarting services, notifying people or channels, opening
or updating incidents, and sharing logs that may contain personal or secret data each need
their own authorization, from the person who owns that decision under the team's process.
Prepare the command or message; do not run or send it. Executing an authorized rollback
follows the craft-delivery ship-change workflow when it is installed.

## Hand off

Use the team's incident format when one exists; otherwise keep it short:

- what happened, with observation times and sources;
- affected and unaffected scope;
- leading explanations with supporting and contradicting evidence;
- the next check and what each result would mean;
- rollback preconditions and what a rollback would not undo;
- the decision needed, and who must authorize it;
- what remains unknown.

Package tools and shared assets: `../../../packages/craft-engineering` relative to this skill directory.
