# Observability and privacy

Nothing is sent remotely unless you configure an OpenTelemetry endpoint. Local usage
telemetry is on by default for `craft` commands, hooks and the status line. It describes
pack operations, never the quality of the engineering result, and it makes no model calls.

On hook-capable hosts the engineering, stories and review packages declare observational
hooks; delivery records the same event through its routing and checkpoint hooks. They never
decide, inject context or block. Observation records one `host.hook` event at session start
and compaction, and any input it could not read in full; a prompt, tool call or turn end is
recorded once, by the hook that acts on it, not again by every installed package. A direct
command records its own operation but does not prove that hooks run.

## What is recorded

Each event is schema-versioned JSON: name and kind (operation, observation or diagnostic),
timestamp, pack version, trace and operation IDs, a pseudonymous session correlation, the
host when known, outcome, duration, a stable reason code on failure and allowlisted
attributes such as selected catalog skills, guidance size, lookup and cache counts, advice and
checkpoints. Hook events also record the package, whether the input was complete,
invalid, oversized or unreadable, the bytes of context the hook returned, how many pieces it
left out to stay under the host's output ceiling, whether a lookup answer was held back by
the session budget and, around a compaction, whether a resume was prepared, had nothing to
restate, was delivered or was left out at the ceiling (`restore`).

Never recorded: prompts, transcripts, code, file contents, paths, search terms, tool output,
commands, environment variables, credentials, raw errors, model names, and consumer
profile, task, repository or account names. Unknown attributes are dropped before storage
or export.

Session correlation is an HMAC with a random project-local key; raw session IDs are never
stored. Without a session ID, events correlate only within one invocation
(`identityScope=invocation`). Pseudonymous is not anonymous: timing and selected skills are
still usage data.

## Local storage

Events go to `events.jsonl` under `.craft/state/telemetry/` (`craft settings` shows the
state directory). The file rotates at 1 MiB with one backup. The
correlation key is `key.json` beside it: delete the key to reset correlation, and the log
files to remove events.

When the log rotates, the events it is about to drop are condensed into `summaries.json`
beside it, so a session stays auditable after its raw events are gone. An entry is one
session, by its pseudonym, or one UTC day of events that carry no session. It keeps counts
only: events by name, failures by event, `craft` command, reason code and state, selected skills,
lookups, and the number, total and slowest duration of hooks. Each event is either in the
log or in a summary, never both, so reports that read the two never count an event twice.

Summaries are kept 30 days after their last event and at most 256 entries, and the file never
exceeds 256 KiB. An entry must pass all three to stay: older than the age limit goes first,
then the oldest past the entry count, then the oldest until the file fits. Each eviction
records the latest instant it dropped, which reports show as the start of the gap. Change the
age and count in `.craft/telemetry.json` (1–365 days, 1–1024 entries); the size cap is fixed:

```json
{"summaries": {"days": 90, "entries": 512}}
```

`craft doctor` shows the log and summary sizes, the limits in force and any gap.
`craft telemetry-forget --summaries` removes every summary.

Telemetry is best effort, not an audit log. Lock contention, a full disk or a bad
configuration can drop events. Drops are reported by a later `TELEMETRY_EVENTS_DROPPED`
diagnostic when possible. Telemetry failures never change a command's result.

Configure it in `.craft/telemetry.json`. To disable local telemetry:

```json
{"local": false}
```

## OpenTelemetry export

```json
{
  "local": true,
  "remote": { "enabled": true, "endpoint": "http://127.0.0.1:4318/v1/traces" }
}
```

The endpoint must be HTTPS, or HTTP on loopback, without credentials, query or fragment.
For authenticated backends, forward through a local collector. Invalid configuration
disables export and records `TELEMETRY_CONFIG_INVALID` locally.

Each `craft` invocation is one trace with its real child operations, exported as OTLP/HTTP
JSON spans (`service.name=engineering-pack`). `craft` posts the batch itself after writing
its output: at most 32 events, 256 KiB, a 300 ms deadline and no retries. HTTPS certificates
are verified by the operating system. Each flush records a local `telemetry.export` result;
a failed export never claims delivery.

## Reports and captures

```sh
craft telemetry-report  --root <project> [--session <id>]
craft telemetry-capture --root <project> --session <id>
craft telemetry-report  --root <project> --capture <capture-id>
craft telemetry-forget  --root <project> --capture <capture-id>
craft telemetry-forget  --root <project> --summaries
```

The report counts retained observations, failures, drops, failed exports and unreadable
records, without raw events or session identifiers. `observed` means a retained event exists.
`unobserved` means unknown, never "not used". Complete history is never claimed. With
`--session`, the report adds the session's `summary` of events the log rotated out and
`source`: `events`, `summaries`, `events+summaries` or `none`.

A failed `craft` command records which command failed (`command`, or `unknown` when Craft
could not read the name), where it stopped (`failedAt`: `command`, `options` or `run`) and a
stable reason code; never its arguments or message. `craft report` lists these failures by
command and reason for its period, from the retained log and the summaries.

A `STATE_UNAVAILABLE` failure names the state Craft could not read or write (`state`), never its
path or content; `craft report` lists these failures by that value. Failures an earlier release
recorded name none.

| `state` | What could not be read or written |
|---|---|
| `binding` | Which task the session is bound to |
| `change-record` | The evidence a commit carries over |
| `checks` | The session's project check runs |
| `conventions` | Which convention proposals were made |
| `decisions` | The decisions the session holds |
| `delivered` | What the session's hooks delivered and counted |
| `discovery` | The session's lookup receipts |
| `handoff` | Earlier sessions offered to a new one |
| `intent` | What the session set out to do, its files and planning evidence |
| `kept-rules` | The rules you kept |
| `ledger` | The value ledger behind `craft report` |
| `next-call` | Context held for the host's next tool call |
| `plan` | Session plans |
| `repository` | The Git state of the project's repositories |
| `restore` | Whether a compaction's resume was given back |
| `services` | The service setup proposal and the trackers prompts named |
| `task` | A bound task's record |
| `tests` | The test runs the session saw |
| `ticket` | The ticket intake, its plan choice and its review offers |
| `turn-review` | What the turn-end review compares |
| `workspace` | Task workspaces |

A checkpoint that cannot be read or saved has its own code, `CHECKPOINT_UNAVAILABLE`.

A capture keeps one report snapshot for an evaluation milestone: up to eight snapshots,
64 KiB in total, never replaced automatically. Captures hold counts only. They cannot replace
retained model outputs and judgments ([evaluation](EVALUATION.md)).

## Limits

- Disabled telemetry produces no diagnostics; an unusable state directory cannot record its
  own failure.
- Failures before `craft` runs (no executable for the platform, a damaged bundle) leave no
  record.
- Telemetry cannot show that guidance was loaded or followed, that a worker ran, or that
  quality improved. Host context occupancy stays unknown unless the host reports it.
