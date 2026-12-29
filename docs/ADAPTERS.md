# Host adapters and hook support

`tooling/export/` builds one bundle per host from `packages/`; `hosts/` holds the hook,
session, feature and planning tables the build reads and `craft` embeds. Every bundle carries the native
runtime and reports per-feature support in `SETUP.json` and `adapter-report.json`; missing host
capabilities are reported as unsupported, not simulated. Installation is in
[INSTALL](INSTALL.md); worker, review and compaction controls are [native phases](HOST-CONTROL.md)
driven by an integration you own.

Builds and fixtures cover layouts, hook payload translation, resource links and relocation.
Live host loading, tool availability, account auth and model behavior are not certified for
any host.

## Export layouts

| Target | Layout | Hooks | MCP |
|---|---|---|---|
| Claude Code | Marketplace with one plugin per package | Plugin hooks | Native config when declared |
| Codex | `.codex-plugin/plugin.json` per package, local marketplace | Manifest `hooks` field, `commandWindows` for PowerShell | `.mcp.json` when declared |
| Cursor | `.cursor/skills` and hook overlay | Project overlay | Declarations only |
| Copilot | `.github/skills`, instructions and hook overlay; in the distribution also a marketplace with one plugin per package | `bash` and `powershell` fields | Declarations only |
| Gemini CLI | `.gemini/skills`, `GEMINI.md` and settings overlay | Bash, or PowerShell on Windows | Declarations only |
| Antigravity | `plugin.json` per package, installed from its folder | `hooks.json` at the plugin root, run by `sh` | Declarations only |
| AGENTS / Agent Skills | `.agents/skills` and instruction bundle | None | None |

- Codex gets no root Agent Plugins 1.0 `plugin.json`: Codex 0.163.0 skips hook loading for that
  format ([upstream issue](https://github.com/openai/codex/issues/47925)). From 0.175.0 Codex
  loads hooks an Agent Plugins `plugin.json` declares
  ([release notes](https://github.com/openai/codex/releases/tag/rust-v0.175.0)); Craft still
  ships only the native `.codex-plugin/plugin.json`, which every recorded Codex build loads.
- Overlay hook commands resolve from the project root. Cursor's Windows hook shell is
  undocumented and unverified.
- Non-Claude skill names carry the package prefix (`craft-engineering-foundations`).
  Every skill folder in every export follows the [Agent Skills](https://agentskills.io/specification)
  naming rules, its folder matches its name, and no two packages export the same name where
  the host has no plugin namespace. Hosts such as OpenCode take a skill's ID from its folder.
- OpenCode reads the export's `skills` folder and loads `plugin/`, which OpenCode runs in its own
  process: it passes each plugin hook's event to the packages' bundled `craft hook opencode` and
  applies the answer. A denial throws, so the tool call fails with the reason; context goes into
  the tool result or a session instructions entry; a held stop is sent as the next prompt. The
  decisions stay in the runtime ([install](INSTALL.md#opencode)).
- Generated skills carry the package's permission rule inline ("Craft guidance grants no
  permission: the project's instructions and the user's scope decide") instead of linking the
  package instructions, so using a skill costs no second read. `AGENTS.md` still ships with each
  package; links are rebased per layout, and `source-capability.json` keeps the canonical manifest.
- No package ships a live MCP connection, and exports grant no tool or model permissions.
- JetBrains and AGENTS depend on an explicit underlying agent; guidance alone executes nothing.
  For guidance-only use of an overlay, drop its hook configuration.

## Hook support

| Target | Before-tool policy | Compaction / recovery |
|---|---|---|
| Claude Code | PreToolUse JSON denial or `permissionDecision: ask`; PreSkillShellCommand JSON denial (2.1.332 or later); exit 2 only when the runtime cannot start | PreCompact snapshot; SessionStart compact delivers the task resume |
| Codex | PreToolUse JSON denial | PreCompact snapshot; SessionStart compact delivers the task resume |
| Cursor | preToolUse permission response | preCompact is observational; task resume at the next tool result |
| Copilot | preToolUse denial or `permissionDecision: ask` (autopilot refuses an ask); no output otherwise | preCompact is a notification; task resume at the next prompt |
| Gemini CLI | BeforeTool denial | PreCompress is advisory; task resume at the next prompt |
| Antigravity | PreToolUse `decision: deny`, `force_ask` for an ask rule (it ignores an earlier always-allow); no output otherwise | No compaction event; task resume at the next prompt |
| AGENTS | Not installed | Explicit checkpoint CLI only |

Checked against the [Claude](https://code.claude.com/docs/en/hooks),
[Codex](https://learn.chatgpt.com/docs/hooks), [Cursor](https://cursor.com/docs/hooks),
[Copilot](https://docs.github.com/en/copilot/reference/hooks-reference) and
[Gemini](https://geminicli.com/docs/hooks/reference/) references on 2026-10-16; Cursor and
Copilot again on 2026-11-05.

Craft's before-tool hooks deny, and ask where the host can hand a call to the user: Claude,
Copilot and Antigravity. Codex treats an ask answer as a failed hook and runs the call, Gemini
ignores ask in BeforeTool and Cursor does not enforce it from hooks, so a rule that asks
refuses there with a reason saying so. Where a call is neither denied nor asked, Copilot,
Claude, Codex, Gemini and Antigravity get no decision, so the user's own approvals apply. Antigravity refuses a
call whose hook answers `{}` and ignores a hook's exit status, so Craft answers nothing there
and denies only with JSON, including when the runtime cannot start. Its prompt hook runs before
every model call; Craft answers only the first of each prompt, so routing context is added
once. Its tool hooks take no context, so standards at an edit are not shown (checked on
Antigravity CLI 1.5.16). Cursor blocks a preToolUse answer
without a `permission`, so every Craft hook answers `allow` there, including hooks that only
observe, and `{"continue":true}` on `beforeSubmitPrompt`. Cursor treats a hook's `allow` as
advisory: it does not override Cursor's allowlist or approval prompts
([forum](https://forum.cursor.com/t/support-authoritative-allow-deny-and-ask-verdicts-from-hooks/161342)).
If Cursor makes it authoritative, this answer changes.

A skill's inline `!` command is no tool call: Claude Code 2.1.332 and later call
`PreSkillShellCommand` for it, which can only block and takes no context, so an ask rule refuses
there. Craft registers it for the safety policy and the read-only review guard alone. An earlier
build ignores the entry in a plugin's hook file and runs the plugin's other hooks; 2.1.331 notes
it only in its debug log (checked with `claude -p`).

Claude Code shows a denied tool call as `PreToolUse:<tool> hook error: <reason>`. The label is
Claude Code's: a minimal hook outside Craft gets it for a JSON `permissionDecision: deny` (exit
0) and for exit code 2, which also prefixes the hook command (checked on 2.1.327). The call is
refused and the model gets the reason; `craft doctor` names this under `refusals`.

Copilot CLI also runs hooks from `.claude/settings.json` and `.claude/settings.local.json`, and
Cursor loads Claude Code hooks. No export writes Craft hooks there. Craft hooks added to those
files, or the Claude or Copilot plugin installed next to a Cursor or Copilot overlay, run twice per event:
denials stay the same, but hints and answers are sent twice.

Each hook runs `craft hook <host> <lifecycle>`: `craft` turns the payload into lifecycle facts,
the engine decides, and `craft` writes the host's native response. Hooks make no model calls and
never activate a skill or pick a model; they add routing hints and run state checks where the
host accepts context (`adapter-report.json` lists it per event).

Failure behavior:

- Input over 1 MiB is not read. Before a shell command, or a tool the input does not name, the
  safety policy and the read-only review deny it when they are on; any other hook stays silent
  and records the event in telemetry. Malformed JSON is not denied.
- A before-shell policy that cannot evaluate denies with a configuration error. PowerShell tool
  names are normalized, so the read-only review policy also covers them.
- Context and observational handlers stay advisory and exit 0 on failure.
- Set `checkpoint.enabled` to `false` to turn off milestone snapshots.

## Host planning features

Hosts have their own question tools, plan approvals, in-session task lists and agents that
start with a context of their own. For each host, `hosts/planning.json` records, per
responsibility (`question`, `approval`, `tasks`, `reviewer`), the host's
feature and tool, what Craft can observe of it with its evidence (`observed`, `documented`,
`unverified`, `none`), what Craft can control, and the one active `path`: `host` or Craft's
`command`. The table is listed as `planningSupport` in `SETUP.json` and `adapter-report.json`.
A host path needs a tool the hooks can name and observation evidence; everywhere else Craft's
command stays the one path.

| Host | Question | Plan approval | Task progress |
|---|---|---|---|
| Claude Code | host: `AskUserQuestion` (documented) | host: the user's answer to the plan's question (documented) | command: `task-step`; task list payload unverified |
| Codex | command: asked in the reply | command: `ticket --approve` | command: `task-step`; `update_plan` in hooks unverified |
| Copilot CLI, Gemini CLI, Antigravity | command | command | command; unverified |
| Cursor | command | command | command; no hook sees the list |
| JetBrains, Gemini extension, AGENTS | command | command | command; no hooks |

Edits wait for the approval on every host whose hooks can refuse a tool, whichever path
records it.

A planned delivery ends with an offer to review the commit with `craft-review:review-change` in
a fresh context: a reviewer that gets the commit range, the ticket and the project's rules, not
the author's notes or check results. On Claude Code the offer names the `Agent` tool. Elsewhere
no agent tool is named, so the offer asks for a separate agent where the agent can start one
and otherwise says the review runs in the same session and is not independent.

## Repository instructions

This repository uses `AGENTS.md` without a root `CLAUDE.md` wrapper. Claude Code reads it when
its [AGENTS support](https://code.claude.com/docs/en/memory#agentsmd) is enabled; restricted
sessions may need an import the consumer adds. The build changes no user settings.
