# Compare a replacement with its baseline

A replaced implementation can pass its own tests and still change what callers observe. Tests
written for the new code check what its author expected; callers depend on what the old code
did. When a change claims compatibility, compare the two revisions directly.

## Fix the comparison

Name the baseline (the revision callers use now) and the candidate by commit, tag or build
identity. Name the caller-visible surface: exit status, output streams, response status and
body, files or records written, messages sent, and errors. Internal calls, timing and
formatting outside that surface are not part of the claim unless a caller depends on them.
Ask the story author which expectations callers rely on and which changes are intended; an
intended change is an accepted difference, not a regression to fix.

## Choose inputs that callers actually send

Start from what existing callers send, not from the new tests. Prefer:

- older formats, flags and defaults that are still documented or still in use;
- boundary values and empty, missing or duplicate input;
- rejected input and failure paths, including what a dependency failure looks like;
- recorded production or fixture inputs when they are available and allowed.

Group inputs that should behave alike and pick from each group, using the techniques in
[testing-strategy](testing-strategy.md). Keep the omitted groups visible.

## Run both on the same inputs

Run baseline and candidate with the same input, configuration and environment, and compare
the caller-visible surface. When calling a dependency twice would add noise (time, random
data, changing remote state) or repeat a side effect (a payment, a message, a write), record
its result once and replay it to both revisions. A difference that comes from a live
dependency rather than from the code is not evidence about the code.

```text
Claim: existing configuration files keep working after the parser is replaced.
Check: for each saved config, run the baseline and the candidate; compare exit status,
stdout and stderr.
A suite that only feeds the new format passes while every older file is rejected.
```

## Record each difference

Shrink a difference to the smallest input that still shows it, and record the first
observable difference (for example: exit 0 on the baseline, exit 2 on the candidate, with the
error message). Classify each one:

- **Regression**: callers rely on the baseline behavior and nobody accepted the change. Record
  it as failed evidence for the criterion, with the reproducing input as the artifact.
- **Accepted change**: the story or a decision names this difference as intended. Record the
  decision and its reason next to the criterion; an accepted change without a reason is
  unresolved.
- **Unresolved**: nobody has decided. Keep it as an open decision for the person who owns the
  caller contract; it blocks a compatibility claim.

A comparison that found no difference supports the claim only for the inputs it ran. State
the input groups covered and those left out.
