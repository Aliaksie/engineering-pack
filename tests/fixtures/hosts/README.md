# Observed host payloads

Hook payloads a released host sent to Craft's hooks in a live session, one file per host:
Antigravity, Claude Code, Codex, Copilot CLI and OpenCode. For OpenCode the payload is the
event Craft's plugin passes to `craft hook`. Each file names the host version and the date it
was observed. Payloads are recorded unchanged except for local paths: `/work/shop` is the
project, `/home/user` the home directory holding the host's own files (`.claude`, `.codex`,
`.copilot`, `.gemini`).

Unlike the frozen runtime contracts, these record what a host sends, not what Craft answered.
`expect` holds only the facts Craft must read from each payload: the tool, its file or files,
a shell call's command, a search's pattern and the places it reads, the prompt, the session, a
test run's result and a continued stop. The
hook tests read every file here as `craft hook` does and compare the facts its handler
receives, on each platform CI runs, so a new file needs no new test. No recorded session
continued a turn end; the hook tests give each host's own field for that instead.

A file may combine more than one session of the same host version: Claude Code's compaction
cases come from a second session that compacted, so they carry their own session id. A case
recorded later, or from a later host build, names its own `observed` date and `version`. Each
host's content search case (Claude Code `Grep`, Copilot CLI `rg`, OpenCode `grep`) records the
key that names the folder it searches. Antigravity CLI 1.5.16 offers no content search tool
in a session; it searches through `run_command`.

A lifecycle event a host did not send in the recorded session is absent. Copilot CLI's
compaction is missing: it runs repository hooks only in a trusted folder, and its one-session
trust, `--trust-folder`, cannot be combined with the `--resume` that compacts a recorded
session. Cursor and Gemini CLI have no file
until a live session records them; payloads are never written by hand.

Add a payload when a host release changes what it sends; keep the old one while that release
is still supported.
