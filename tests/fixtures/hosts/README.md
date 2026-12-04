# Observed host payloads

Hook payloads a released host sent to Craft's hooks in a live session, one file per host:
Antigravity, Claude Code, Codex, Copilot CLI and OpenCode. For OpenCode the payload is the
event Craft's plugin passes to `craft hook`. Each file names the host version and the date it
was observed. Payloads are recorded unchanged except for local paths: `/work/shop` is the
project, `/home/user` the home directory holding the host's own files (`.claude`, `.codex`,
`.copilot`, `.gemini`).

Unlike the frozen runtime contracts, these record what a host sends, not what Craft answered.
`expect` holds only the facts Craft must read from each payload: the tool, its file or files,
a shell call's command, the prompt, the session, a test run's result and a continued stop. The
hook tests replay every file here on each platform CI runs, so a new file needs no new test.

A lifecycle event a host did not send in the recorded session is absent. Copilot CLI's
compaction is missing: it runs repository hooks only in a trusted folder, and its one-session
trust, `--trust-folder`, cannot be combined with the `--resume` that compacts a recorded
session. Cursor and Gemini CLI have no file
until a live session records them; payloads are never written by hand.

Add a payload when a host release changes what it sends; keep the old one while that release
is still supported.
