# Version skew fixtures

`<version>/` holds what a released `craft` binary wrote in one short Claude session, so that
`cargo test -p craft-application --test skew_replay` can replay it with the current build:
the user's `preferences.json`, the project's `.craft/project.json` and its `.craft/state`
(stored as `state/`, since `.craft/state` is ignored by Git). The session ran hooks at
startup, prompt, edit, test run, compaction and turn end, saved a checkpoint and ran a
commit-stage check.

`node tests/fixtures/skew/capture.mjs <released-craft-binary> <new-directory>` records it:
an isolated `HOME`, a repository committed with a fixed author and date (the replay recreates
the same commit), then the hook sequence; it stops on any command that exits non-zero. Copy
`home/.config/craft/preferences.json`, `project/.craft/project.json` and `project/.craft/state`
without lock files.

State formats are compatibility contracts: a replay failure is a regression to fix in the
reader, not a reason to recapture.

| Fixture | Binary |
|---|---|
| `0.0.6/` | `v0.0.6` release asset, `aarch64-apple-darwin` |
| `0.0.7/` | `v0.0.7` release asset, `aarch64-apple-darwin`; also an explicit `checkpoint-save` handoff |
| `0.0.12-rollback/` | `v0.0.12` and `v0.0.11` release assets, `aarch64-apple-darwin` |

`0.0.12-rollback/` is a rollback, recorded with
`node tests/fixtures/skew/capture-rollback.mjs <0.0.12-binary> <0.0.11-binary> <new-directory>`:
0.0.12 counted a weakened test in one session, then 0.0.11 resumed that session and ran a second
one. `ledger-before.json` is the value ledger before the rollback.
