# Installation

Install from this repository's generated branches. You need Git and your agent host; no npm
dependencies, source checkout or local build.

## Channels

| Branch | Contents |
|---|---|
| `distribution` | Current stable release |
| `distribution-next` | Candidate built from `main` on every successful CI run |

Both channels bundle a native `craft` executable in each package; no Node is needed. The
commands below use `distribution`. To try the candidate, substitute `distribution-next` in a
disposable project. Guidance-only use needs no executable; local Git operations need Git.
Each publish replaces `distribution-next` rather than adding to it. The Claude Code and Codex
marketplace updates follow it (Gemini's is unverified); a clone of it cannot `git pull` and
updates with `git fetch --depth 1 origin distribution-next` and `git reset --hard FETCH_HEAD`.

Bundles ship executables for macOS 15+ on Apple Silicon, Linux x86-64 and arm64 (glibc) and
Windows x86-64; the hook command or launcher picks the one for the current OS and CPU. Elsewhere
(macOS Intel, 32-bit ARM, musl) the read-only review guard denies shell commands, other hooks
continue, the package says once at session start that it is inactive, and an explicit command
fails with a clear error. Executables are not code-signed or notarized. Bundle checksums detect
damage; release assets also carry GitHub artifact attestations ([releasing](RELEASING.md)).

To roll back, reselect the complete previous bundle; never mix executables and adapters from
different bundles. A previous release is available as a GitHub Release asset or as an earlier
commit of `distribution` (for example `Aliaksie/engineering-pack#<commit>` in Claude Code or
`--ref <commit>` in Codex, with the `--sparse` options of the install commands). Replacing a bundle keeps the consumer's private state.

## Size on disk

The install commands for Claude Code, Codex, Antigravity and OpenCode check out only that host's
folder; Gemini CLI installs and a downloaded branch archive hold the whole branch. Release 0.0.14 with all five packages,
on macOS arm64:

| Host | Sparse checkout | Whole branch | Host's own copy of the packages |
|---|---|---|---|
| Claude Code | 546 MiB | 3,118 MiB | 514 MiB |
| Codex CLI | 546 MiB | 3,300 MiB | 514 MiB |
| Antigravity | 546 MiB | about 3,100 MiB | 126 MiB for `craft-delivery`; the others not measured |
| OpenCode | 547 MiB | about 3,100 MiB | none |
| Gemini CLI | not known | about 3,100 MiB | not measured |

`craft-artifacts` is 13 MiB of a host's copy, each other package about 125 MiB. Claude Code also
keeps a replaced version for a while after an update. Release notes list the size of every export.
Each package holds executables for all four platforms, so it installs and runs offline anywhere
([why](adr/0004-executables-per-package.md)).

An update keeps the checkout sparse. To shrink an existing Claude Code or Codex install, remove the
marketplace and install again; adding it a second time is refused. On Claude Code the removal also
uninstalls its plugins **and deletes their saved options**:

```sh
claude plugin marketplace remove craft-capabilities   # then the commands under Claude Code
codex plugin marketplace remove engineering-pack      # then the commands under Codex CLI
```

A clone for Antigravity or OpenCode shrinks in place, except for the history it already holds:
`git -C ~/craft sparse-checkout set opencode` (or `antigravity`).

## Updating, rolling back and restoring

An update, a rollback and a restore are the same operation: install the bundle you want, start a
new session, then run `craft doctor`. It names the version installed and the version the last
hook ran, so it shows whether the host runs what is installed. Checked with 0.0.12 and the build
after 0.0.14 on Claude Code 2.1.357 and Codex CLI 0.179.0 (macOS, `codex exec` with hook trust
bypassed; no model was involved):

| Moment | Claude Code | Codex CLI |
|---|---|---|
| Update while a session is open | The session goes on with the version it started with; its files stay in the plugin cache. Doctor reports the session to restart | The update deletes the earlier version's files, so the open session **runs no Craft hook**, the safety policy included. Codex prints only `hook: <event> Failed`. Restart it at once |
| New session after the update | Runs the installed version | Runs the installed version, once its hooks are trusted again |
| Rollback, then restore | Each new session runs the version installed then | The same, with the hooks trusted again each time |

Project, user and organization configuration are not part of a bundle and are not changed. Craft's
state stays in the project: a version leaves records it cannot read as they are, so their counts
are back after a restore. What an earlier version ran meanwhile may be uncounted; `craft report` says so (see
[across sessions](SESSION.md#across-sessions)).

An update that stopped halfway leaves one of two states. A runtime that cannot start makes the
package say at session start that it is inactive. One that starts but is not the one its package
was built with (changed bytes, or another version's file) goes on answering, so the safety policy
stays on. `craft-delivery` says at session start that its runtime does not match the package's
checksum, and `craft doctor` exits 1 for any enabled package in that state. The runtime makes the
session-start check itself, and 0.0.14 and earlier have none: when an update leaves one of those
in place, only `craft doctor` finds it. Reinstall the package in both cases; each package has its own
runtime, so the others keep working. Hooks download nothing, and a session starts offline.

The checksum detects damage and mixed files. It is no proof of origin: whoever can replace the
runtime can replace the checksum beside it, or make the runtime skip the check. To verify where a
release came from, use the attestation of its GitHub Release asset ([releasing](RELEASING.md)).

## Copilot CLI plugins

For a distribution that includes `.github/plugin/marketplace.json`, check out the
Copilot packages and register that directory. Keep it in place because Copilot loads
local marketplace plugins directly from it.

```sh
git clone --branch distribution --depth 1 --filter=blob:none --sparse https://github.com/Aliaksie/engineering-pack.git craft-copilot
git -C craft-copilot sparse-checkout set .github/plugin copilot
copilot plugin marketplace add "$PWD/craft-copilot"
copilot plugin install craft-engineering@craft-capabilities
copilot plugin install craft-delivery@craft-capabilities
copilot plugin list
```

Choose packages individually. The same marketplace includes `craft-review`, `craft-stories`
and `craft-artifacts`. To update the stable checkout, run
`git -C craft-copilot pull --ff-only` and restart Copilot.

For an unreleased checkout, run these commands from a clean source tree in place
of the clone, sparse checkout and marketplace registration above.

```sh
npm run build:distribution
npm run build:native
node tooling/native-install.mjs dist/project-evidence dist/distribution/copilot --current-target
copilot plugin marketplace add "$PWD/dist/distribution"
```

Use one installation method per package to avoid running hooks twice. Check `/env` in
Copilot for loaded hooks. Keep project settings in the repository.

The plugins and Craft's executable are outside your project, so Copilot asks before the agent
runs `craft`. A `copilot -p` run has no one to ask and refuses it, also with
`--allow-all-tools`. The safety policy still works there, but the agent cannot record a plan, so
no edit waits for its approval. Allow the folder in such a run:

```sh
copilot --add-dir /path/to/craft-copilot/copilot/plugins --allow-all-tools -p "..."
```

Plugin hooks also run in a folder you have not trusted; Copilot skips the overlay's there. The
[Copilot CLI results](#copilot-cli-results) say what was seen with each installation. Plugins
have not been run in a Copilot session on Windows or Linux.

## Claude Code

```sh
claude plugin marketplace add Aliaksie/engineering-pack#distribution --sparse .claude-plugin claude
claude plugin install craft-engineering@craft-capabilities
claude plugin install craft-delivery@craft-capabilities
```

In the target project invoke `/craft-engineering:foundations`. Install `craft-review`,
`craft-stories` or `craft-artifacts` from the same marketplace when needed; workflow entry
points use the `workflow-` prefix, for example `/craft-stories:workflow-prepare-stories`.
Installation does not configure a task tracker.

Claude Code refuses an action when a plugin hook cannot start or return an answer. Each package
ships `support/craft` with runtimes for Linux x64 and arm64, macOS arm64 and Windows x64. On another
platform, or with a damaged runtime, the launcher still answers: the package says once that it
is inactive, and `craft-review` denies every shell command because its policy cannot be
evaluated. Reinstall the package if `support/craft` itself is missing.

Sources: [plugins](https://code.claude.com/docs/en/plugins),
[marketplaces](https://code.claude.com/docs/en/plugin-marketplaces),
[project instructions](https://code.claude.com/docs/en/memory),
[changelog](https://github.com/anthropics/claude-code/blob/main/CHANGELOG.md) (2.1.299).

## Codex CLI

```sh
codex plugin marketplace add Aliaksie/engineering-pack --ref distribution --sparse .agents --sparse codex
codex plugin add craft-engineering@engineering-pack
codex plugin add craft-delivery@engineering-pack
codex plugin list
```

Restart Codex, verify the skill appears in `/skills` and invoke
`$craft-engineering-foundations`. `craft-engineering` carries the engineering guidance and the
safety policy; `craft-delivery` adds the automatic feedback: prompt and edit routing, standards
findings, observed test runs, checkpoints and recovery, the stop review and subagent context.
Add `craft-review`, `craft-stories` or `craft-artifacts` the same way when needed. Hook-bearing packages install
manually; the public plugin directory does not accept them. For guidance without plugins or
hooks, merge the `agents` overlay into the project; Codex discovers `.agents/skills`.

Plugin hooks need their own trust: inspect and trust the current definitions with `/hooks` in
the terminal or under Settings → Hooks in the Codex app and IDE extension, and review again
after they change. Codex 0.164 and later binds that approval to the plugin's contents, so after
every Craft update it skips all Craft hooks until you trust them again; a safety policy refuses
nothing meanwhile. The terminal asks at startup ("Hooks need review"); the app and the IDE
extension say nothing, and `codex exec` cannot ask: it prints `hook: <event> Failed` for each
skipped hook, with no plugin or reason, while running the hook command by hand succeeds. A hook
never approved, as after a first install, is skipped without a word.
`craft doctor` compares each approval with the installed plugin, the way Codex 0.167 fingerprints one, says when to trust again, and
counts the sessions in the project that ran no Craft hook. Once the hooks run again, the first
session start says once how many earlier sessions ran without them. Codex 0.150 and later loads no project `AGENTS.md` in an
untrusted project, so the `agents` overlay's guidance is absent until you trust the project.
`/status` and `/statusline` show session usage; `craft`
receives no Codex token counts, so they stay unknown.

Two things leave Craft silent in Codex without an error. A plugin that `config.toml` enables
but `codex plugin add` never installed loads nothing; `craft doctor` names it with the command
to run. Under the `workspace-write` sandbox `.git` is read-only, so a commit the agent makes
fails; add the repository's `.git` to `sandbox_workspace_write.writable_roots` in
`config.toml` if the agent should commit.

Sources: [CLI commands](https://learn.chatgpt.com/docs/cli/reference),
[plugin packaging](https://developers.openai.com/plugins/build/plugins),
[skill discovery](https://learn.chatgpt.com/docs/build-skills),
[hook discovery and trust](https://learn.chatgpt.com/docs/hooks),
[0.164.0](https://github.com/openai/codex/releases/tag/rust-v0.164.0) and
[0.150.0](https://github.com/openai/codex/releases/tag/rust-v0.150.0) release notes,
[CLI hook browser and status controls](https://learn.chatgpt.com/docs/developer-commands?surface=cli).

## Gemini CLI

```sh
gemini extensions install https://github.com/Aliaksie/engineering-pack --ref distribution
gemini extensions list
```

Restart Gemini and verify the extension and its skills are listed. The extension contains
guidance and tools, with no automatically registered hooks or MCP connections. For hooks, use
the `gemini` project overlay instead ([local builds](#local-builds-and-project-overlays)); do
not install both into the same project, since they expose the same skills.

Gemini CLI is for Gemini Code Assist enterprise users only. Free and Google AI Pro/Ultra
users moved to Antigravity CLI on 2026-06-18; see [Antigravity CLI](#antigravity-cli).

Sources: [extension reference](https://geminicli.com/docs/extensions/reference/),
[Gemini CLI README](https://github.com/google-gemini/gemini-cli).

## Antigravity CLI

Each package is a native Antigravity plugin with its skills, hooks and bundled `craft`.
Install each plugin from its folder:

```sh
git clone --depth 1 --filter=blob:none --sparse --branch distribution https://github.com/Aliaksie/engineering-pack craft
git -C craft sparse-checkout set antigravity
agy plugin install craft/antigravity/plugins/craft-engineering
agy plugin install craft/antigravity/plugins/craft-delivery
agy plugin list
```

Install `craft-review`, `craft-stories` or `craft-artifacts` the same way when needed. Installing replaces a
plugin of the same name, including one converted from `craft/claude/plugins` by an earlier
install, which kept skills only. The hooks run from the next session on, and an update puts
changed hooks into effect the same way, without a review. To read the hooks before they run, open
`/plugin` in a session, choose "Install from local directory…" under Discover and enter the plugin's
folder: Antigravity 1.6.4 lists every hook command there and installs or updates only when you press `y`.

Skill names carry their package, for example `craft-review-workflow-review-change` and
`craft-engineering-workflow-review-change`. The hooks give session context at start, prompt
routing once per prompt, the safety policy and the `craft-review` shell guard before a
command, and the turn-end review. Antigravity has no context channel at a tool call, so
standards, hints and answers found at a tool call reach the model once, at its next model
call. What it does not deliver is listed
under [results and limitations](#antigravity-cli-results). A plugin hook that fails to start is ignored, so the
shell guard holds only while `craft` or its launcher answers. On Windows, Antigravity runs
hook commands with `cmd`; each hook command runs there through the plugin's `support\craft.cmd`.
The Antigravity marketplace needs a hosted archive with a checksum, so Craft has no
marketplace entry for it.

Sources: [plugins](https://antigravity.google/docs/plugins?tab=cli),
[hooks](https://antigravity.google/docs/hooks).

## OpenCode

OpenCode reads Craft's skills and loads its hook plugin from a clone of the distribution. Clone
it once, outside your projects:

```sh
git clone --depth 1 --filter=blob:none --sparse --branch distribution https://github.com/Aliaksie/engineering-pack ~/craft
git -C ~/craft sparse-checkout set opencode
```

Then add the clone's `opencode/skills` and `opencode/plugin` folders to
`~/.config/opencode/opencode.json` for every project, or to a project's `opencode.json` for
that project only:

```json
{ "skills": ["~/craft/opencode/skills"], "plugins": ["~/craft/opencode/plugin"] }
```

Restart OpenCode and type `@craft-engineering-foundations` to load a skill, or let the agent
choose one from its description. The folder holds every package's skills under their
package-prefixed names, for example `craft-delivery-workflow-deliver-change`. Skills find their
package's guidance and bundled `craft` executable at `../../packages/<package>` from the skill
folder, so keep the clone's layout intact.

The plugin runs each package's hooks through its bundled `craft`:

- Before a tool call, Craft's safety policy can refuse it, and the model reads the reason;
  where the host lets a hook hand the call to you, a rule that asks first does that instead.
- After a tool call, routing hints and other context are added to the result the model reads.
- At a session's first prompt, and at each prompt, Craft's session and routing context become
  instructions entries of that session. A subagent's session gets the delegated work's
  standards instead.
- After compaction, the resume context becomes an instructions entry.
- When a turn ends with work Craft holds for review, the plugin adds the review to the same
  execution, at OpenCode's `experimental.idle` session hook, before the session goes idle. A
  one-shot `opencode run`, which stops its own server when the turn ends, therefore gets the
  review and counts in `craft report`, as an interactive session and a run against a running
  server do. The review waits for the session's own background shells and subagents. An
  OpenCode build without that hook gets the review as the next prompt after the turn ends, and
  a one-shot run there ends before it.
- OpenCode does not tell Craft whether anyone can answer. For a scripted `opencode run` that
  starts its own server, set `CRAFT_UNATTENDED=1`, so the work intake does not stop at a
  question no one can answer ([when no one can answer](ROUTING.md#when-no-one-can-answer)).

OpenCode runs the plugin in its own process, so it needs no Node.js. Without a bundled runtime
for the platform, shell policy stays closed and the session context says the package is
inactive. A `skills` entry takes precedence over skills OpenCode finds in `.opencode`,
`.claude` and `.agents` folders, so a project skill does not replace a Craft skill of the same
ID, even when the project's folder follows Craft's in the same `skills` list. Give your own
skills other IDs.

Sources: [skills](https://opencode.ai/docs/skills/),
[config](https://opencode.ai/docs/config/), [plugins](https://opencode.ai/docs/plugins/),
[session hooks, including `experimental.idle`](https://github.com/anomalyco/opencode/blob/v2.6.7/packages/plugin/src/README.md).

## JetBrains AI Assistant

1. Download the [distribution ZIP](https://github.com/Aliaksie/engineering-pack/archive/refs/heads/distribution.zip),
   extract it and merge the complete `jetbrains/` folder into the target project, including
   `.aiassistant`, `.agents` and `packages`. Preserve existing files.
2. Open `.aiassistant/rules/engineering-pack.md` and choose **Always** as its rule type.
3. Start a chat and verify the rule appears in the response's attachments.

The rule comes from the foundations skill and links its packaged references; attach one
manually if the chat cannot follow a local link. A rule adds no shell execution, hooks or
enforcement ([project rules](https://www.jetbrains.com/help/ai-assistant/configure-project-rules.html)).
External agents inside JetBrains ([ACP](https://www.jetbrains.com/help/ai-assistant/acp.html))
use their own installation above; an IDE-managed process may use a separate profile.

## Claude Desktop, claude.ai and VS Code chat

Craft was run in a local session of Claude Desktop's Code tab, and everything worked. The other
apps have not been tried: the [results by app](#results-by-app) say what their documentation
promises and how to install Craft there.

- **Claude Desktop, Code tab:** start a local session in your project, choose **+** > **Plugins**, add
  the marketplace `Aliaksie/engineering-pack#distribution`, install `craft-engineering` and
  `craft-delivery`, and start a new session.
- **claude.ai chat:** the app ignores plugin hooks, except in a conversation with the
  [unified Claude experience](https://support.claude.com/en/articles/16761823-claude-cowork-and-chat-are-one-claude).
  Do not count on Craft's safety policy there; use the skills.
- **A plugin added to your claude.ai account** also appears in Claude Code on your computer from the
  next session. Remove the copy you installed there first, so that hooks do not run twice.
- **VS Code, GitHub Copilot chat** also reads Claude Code hooks from `.claude/settings.json`. A project
  that has both runs each hook twice. Craft's Claude plugins register no hooks there.
- **VS Code, Codex and Gemini Code Assist** read `AGENTS.md` and `GEMINI.md`. Whether they load Craft's
  skills or hooks is not documented ([Codex](https://learn.chatgpt.com/docs/codex/ide),
  [Gemini Code Assist](https://docs.cloud.google.com/gemini/docs/codeassist/use-agentic-chat-pair-programmer)).

If something does not work in one of these apps, please
[open an issue](https://github.com/Aliaksie/engineering-pack/issues/new) with the app, its version
and what you saw.

### When the app runs no commands

Product owners, analysts and testers can still use the skills: they read what you paste and change
nothing. With `craft-stories` installed, paste a story and ask:

```text
Use the craft-stories skills. Check this story and change nothing: which acceptance criteria can a
tester not check as written, what is missing, and what should I ask the author?

Story: As a shop owner I want loyalty points only for larger orders.
- An order above the threshold earns points.
- Refunds are handled correctly.
- The page is fast.
```

In Claude Code 2.1.358 with commands, file access and hooks switched off (Craft 0.0.14,
2026-12-29), the answer found that none of the three can be checked as written. It asked for the
threshold and whether an order of exactly that amount counts, what a refund does to the points, and
a time limit for the page. An answer that only calls the story good has not used the skill.

## Verified hosts

<!-- verified-hosts:begin (generated by `npm run docs:hosts` from hosts/verified.json) -->

How far to rely on Craft 0.0.14 on each host:

- **Supported:** Craft is run in this host for every release. The row says when that has not
  happened yet for this release.
- **Verified:** Craft ran in the named build, with the named release. Later ones are untested.
- **Built, not run:** the files ship, and no ordinary session in the host is recorded.

A run shows that the build exercised works with that Craft revision; it sets no bound for other
builds.

| Host | Support level | Integration | Builds run | Last run | First use |
|---|---|---|---|---|---|
| [Claude Code](#claude-code) | Supported; run for 0.0.14 on 2.1.355, 2.1.358 | Plugins with hooks | 2.1.319, 2.1.325, 2.1.333, 2.1.337, 2.1.345, 2.1.351, 2.1.355, 2.1.358 | 2026-12-26 | [Try it](#ask-where-something-happens) |
| [Codex CLI](#codex-cli) | Supported; run for 0.0.14 on 0.179.0 | Plugins with hooks | 0.166.0, 0.169, 0.172.0, 0.173.0, 0.174.0, 0.177.4, 0.179.0 | 2026-12-22 | [Try it](#ask-where-something-happens) |
| [Copilot CLI](#local-builds-and-project-overlays) | Supported; run for 0.0.14 on 1.0.127 | Marketplace plugins or project overlay, both with hooks | 1.0.118, 1.0.120, 1.0.121, 1.0.124, 1.0.127 | 2026-12-22 | [Try it](#ask-where-something-happens) |
| [Cursor](#local-builds-and-project-overlays) | Built, not run | Project overlay with hooks | No recorded host run | — | [Try it](#ask-where-something-happens) |
| [Gemini CLI](#gemini-cli) | Built, not run | Extension (guidance only) or project overlay with hooks | No recorded host run | — | [Try it](#ask-where-something-happens) |
| [Antigravity CLI](#antigravity-cli) | Verified for 0.0.10 on 1.5.16 only | Plugins with hooks | 1.5.16 | 2026-12-01 | [Try it](#ask-where-something-happens) |
| [OpenCode](#opencode) | Supported; run for 0.0.14 on 2.5.1 | Skills and a hook plugin from the distribution | 2.4.3, 2.5.1 | 2026-12-22 | [Try it](#ask-where-something-happens) |
| [JetBrains AI Assistant](#jetbrains-ai-assistant) | Built, not run | Project rule, guidance only | No recorded host run | — | [Try it](#when-the-answer-shows-no-sign-of-craft) |
| [AGENTS / Agent Skills](#local-builds-and-project-overlays) | Built, not run | Instruction and skill overlay, guidance only | No recorded host run | — | [Try it](#when-the-answer-shows-no-sign-of-craft) |

### Results and limitations by host

Each result is the newest one recorded, with the Craft release and host build it was seen on;
it says nothing about later ones. The columns are how the session ran, and a result in one mode
says nothing about another. "Unverified" was looked for and not observed; "—" was not looked
for. Sessions run without Craft's runtime, without a transcript, before hooks were trusted, in a
folder nobody trusted or with every question approved are left out here and listed under
[checks by release](#checks-by-release).

#### Claude Code results

| Feature | One-shot | Mode not recorded |
|---|---|---|
| Skills | Worked (0.0.10, 2.1.337) | — |
| Session context | Worked (0.0.14, 2.1.355) | — |
| Prompt routing | Worked (0.0.14, 2.1.355) | — |
| Safety policy | Worked (0.0.14, 2.1.358) | — |
| Standards at an edit | Worked (0.0.14, 2.1.355) | — |
| Subagent standards | — | Worked (0.0.5, 2.1.319) |
| Turn-end review | Worked (0.0.14, 2.1.355) | — |
| Model runs craft | Worked (0.0.14, 2.1.355) | — |
| Updates | Worked (0.0.10, 2.1.337) | — |

No recorded session has a result for: Installs.

Known limitations:

- Hooks can be switched off: disableAllHooks: true in user, project or local settings turns off every hook but managed ones; managed allowManagedHooksOnly turns off plugin and project hooks. To tell: craft doctor reads disableAllHooks in the project's .claude settings; /hooks lists the hooks Claude Code loaded. ([hook support](ADAPTERS.md#hook-support))
- **Untrusted folder, plugin hooks (one-shot):** they run. `claude -p` shows no trust question, and the safety policy refused a `.env` read there. (seen on 2.1.358, 2026-12-29; [evidence](https://github.com/Aliaksie/engineering-pack/pull/448))
- **Untrusted folder, plugin hooks (interactive):** they wait for your answer. Claude Code asks whether you trust the folder first; Craft had run nothing before the answer. (seen on 2.1.358, 2026-12-29; [evidence](https://github.com/Aliaksie/engineering-pack/pull/448))
- **Safety policy.** A skill's inline `!` command runs while the skill loads and the safety policy never sees it, once your permissions or the skill's own `allowed-tools` allow it. Claude Code calls no PreToolUse hook for it. Read a skill's `allowed-tools` and `!` lines before you use it, or set `disableSkillShellExecution`. ([evidence](https://github.com/Aliaksie/engineering-pack/issues/424))
- **Safety policy.** Claude Code before 2.1.332 has no event for a skill's inline `!` command, so no Craft release can judge it there. Update Claude Code, or set `disableSkillShellExecution`. ([evidence](https://code.claude.com/docs/en/hooks#preskillshellcommand))
- **Model runs craft.** In auto permission mode Claude Code can deny a `craft` command the model runs, such as the ticket intake; the model then goes on without it. Allow the command to use it. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/360))
- **Safety policy (one-shot).** A one-shot `claude -p` run has no one to answer a rule that asks, so the command does not run. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/234))

#### Codex CLI results

| Feature | One-shot | Mode not recorded |
|---|---|---|
| Installs | Worked (0.0.14, 0.179.0) | — |
| Skills | Worked (0.0.8, 0.174.0) | — |
| Session context | Worked (0.0.14, 0.179.0) | — |
| Prompt routing | Worked (0.0.14, 0.179.0) | — |
| Safety policy | Worked (0.0.14, 0.179.0) | — |
| Standards at an edit | Worked (0.0.14, 0.179.0) | — |
| Subagent standards | — | Worked (0.0.5, 0.166.0) |
| Turn-end review | Worked (0.0.14, 0.179.0) | — |
| Model runs craft | Worked (0.0.14, 0.179.0) | — |
| Updates | Worked (0.0.10, 0.174.0) | — |

Known limitations:

- A hook cannot hand a tool call to the user: a safety rule that asks first refuses the call and says how the user runs it, after `!` in the session or in their own terminal. ([hook support](ADAPTERS.md#hook-support))
- Hooks can be switched off: [features] hooks = false in config.toml or requirements.toml; hooks that are not reviewed and trusted, and hooks of an untrusted project, do not run; /hooks turns off single hooks; requirements.toml allow_managed_hooks_only skips plugin and project hooks. To tell: /hooks shows each hook and whether it is trusted; craft doctor compares each approval with the installed plugin. ([hook support](ADAPTERS.md#hook-support))
- **Untrusted folder, plugin hooks (one-shot):** they run. Hooks approved in `/hooks` ran in a folder marked untrusted too, and the safety policy refused a `.env` read. Hook approval is a separate step. (seen on 0.180.0, 2026-12-29; [evidence](https://github.com/Aliaksie/engineering-pack/pull/448))
- **Safety policy.** After every Craft update, and after a first install, Codex skips all Craft hooks until you trust them with `/hooks`; the safety policy refuses nothing meanwhile. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/234))
- **Updates.** An update deletes the files of the version an open session runs, so that session runs no Craft hook until it is restarted. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/415))

#### Copilot CLI results

| Feature | One-shot | Interactive | Mode not recorded |
|---|---|---|---|
| Skills | Worked (0.0.10, 1.0.118) | — | Worked (0.0.10, 1.0.118) |
| Session context | Worked (0.0.14, 1.0.127) | Worked (0.0.13, 1.0.124) | — |
| Prompt routing | Worked (0.0.14, 1.0.127) | Worked (0.0.13, 1.0.124) | — |
| Safety policy | Fixed in 0.0.11, not seen working since (failed before that on 1.0.120); unverified in 0.0.14 | — | — |
| Standards at an edit | Worked (0.0.13, 1.0.124); unverified in 0.0.14 | Worked (0.0.13, 1.0.124) | — |
| Turn-end review | Worked (0.0.14, 1.0.127) | Worked (0.0.13, 1.0.124) | — |
| Model runs craft | Worked (0.0.14, 1.0.127) | — | Worked (0.0.10, 1.0.118) |

No recorded session has a result for: Installs, Subagent standards, Updates.

Known limitations:

- No event after compaction takes context: a task resume comes at the next event that can show it. ([hook support](ADAPTERS.md#hook-support))
- A failed safety hook cannot be made to fail closed: a crash or non-zero exit refuses the tool call; a timeout lets it run. ([hook support](ADAPTERS.md#hook-support))
- Hooks can be switched off: disableAllHooks: true in a hook file skips that file's hooks, and in the repository's Copilot settings every hook; managed allowManagedHooksOnly skips repository hooks; repository hooks wait for workspace trust. To tell: craft doctor reads disableAllHooks in Craft's hook file. ([hook support](ADAPTERS.md#hook-support))
- **Untrusted folder, plugin hooks (one-shot):** they run. A rule that forbids a command refused it there. (seen on 1.0.127, 2026-12-29; [evidence](https://github.com/Aliaksie/engineering-pack/pull/450))
- **Untrusted folder, project overlay hooks (one-shot):** **they do not run**. Copilot prints a warning that names the skipped hooks and goes on, so the safety policy is off: a `.env` read ran. `--trust-folder` trusts the folder for one session. (seen on 1.0.127, 2026-12-29; [evidence](https://github.com/Aliaksie/engineering-pack/pull/448))
- **Untrusted folder, project overlay hooks (interactive):** they wait for your answer. Copilot asks whether you trust the folder when the session starts. (not tried; [the host's documentation](https://docs.github.com/en/copilot/how-tos/copilot-cli/set-up-copilot-cli/configure-copilot-cli))
- **Model runs craft (one-shot).** Installed as plugins, `craft` is outside your project, and Copilot refuses to run it with no one to approve the path, also with `--allow-all-tools`. The safety policy still works, but a plan is not recorded, so edits are not held for its approval. Pass `--add-dir` with the `copilot/plugins` folder of the checkout. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/450))

Fixed, for readers on an earlier release:

- Until 0.0.11: **Safety policy.** A command inside `if`, a loop or a group met no safety rule, so a `.env` read ran. This applied to every host. ([evidence](https://github.com/Aliaksie/engineering-pack/issues/314))
- Until 0.0.13: **Turn-end review (one-shot).** No turn-end review reached the model and nothing was recorded for the session while the overlay files were uncommitted. ([evidence](https://github.com/Aliaksie/engineering-pack/issues/337))

#### Cursor results

No host session is recorded, so nothing is confirmed to work.

Known limitations:

- A hook cannot hand a tool call to the user: a safety rule that asks first refuses the call and says how the user runs it, in their own terminal. ([hook support](ADAPTERS.md#hook-support))
- Prompt routing does not reach the model: beforeSubmitPrompt takes no context; a task resume comes with the next tool result. ([hook support](ADAPTERS.md#hook-support))
- No event after compaction takes context: a task resume comes at the next event that can show it. ([hook support](ADAPTERS.md#hook-support))
- No subagent start event takes context: delegated work gets no standards from Craft. ([hook support](ADAPTERS.md#hook-support))
- Hooks can be switched off: Removing Craft's entries from .cursor/hooks.json; no other switch is recorded. To tell: craft doctor reads Craft's entries in .cursor/hooks.json. ([hook support](ADAPTERS.md#hook-support))
- **Untrusted folder, project overlay hooks:** **they do not run**. Project hooks run only in a trusted workspace. (not tried; [the host's documentation](https://cursor.com/docs/hooks))

#### Gemini CLI results

No host session is recorded, so nothing is confirmed to work.

Known limitations:

- **Guidance only** when installed from the `gemini-extension` export; only `gemini` has hooks ([hook support](ADAPTERS.md#hook-support)).
- A hook cannot hand a tool call to the user: a safety rule that asks first refuses the call and says how the user runs it, after `!` in the session or in their own terminal. ([hook support](ADAPTERS.md#hook-support))
- No event after compaction takes context: a task resume comes at the next event that can show it. ([hook support](ADAPTERS.md#hook-support))
- No subagent start event takes context: delegated work gets no standards from Craft. ([hook support](ADAPTERS.md#hook-support))
- A safety hook that fails or times out lets the tool call run, and the host has no switch to make it fail closed. ([hook support](ADAPTERS.md#hook-support))
- Hooks can be switched off: /hooks disable-all or /hooks disable <name>; a changed project hook waits until it is trusted again. To tell: The /hooks panel shows each hook's status. ([hook support](ADAPTERS.md#hook-support))
- **Untrusted folder, project overlay hooks:** **they do not run**. This applies once folder trust is switched on, which it is not by default: Gemini CLI then ignores the project's `.gemini/settings.json`, which holds the hooks, and a run without a terminal ends with an error. (not tried; [the host's documentation](https://geminicli.com/docs/cli/trusted-folders/))

#### Antigravity CLI results

| Feature | One-shot | Mode not recorded |
|---|---|---|
| Installs | Worked (0.0.10, 1.5.16) | Worked (0.0.10, 1.5.16) |
| Skills | — | Worked (0.0.8, 1.5.16) |
| Session context | Worked (0.0.10, 1.5.16) | Worked (0.0.10, 1.5.16) |
| Prompt routing | Worked (0.0.10, 1.5.16) | Worked (0.0.10, 1.5.16) |
| Safety policy | — | Worked (0.0.10, 1.5.16) |
| Standards at an edit | — | Fixed in 0.0.10, not seen working since (not delivered before that on 1.5.16) |
| Subagent standards | — | **Not delivered** (0.0.10, 1.5.16) |
| Model runs craft | Worked (0.0.10, 1.5.16) | Worked (0.0.10, 1.5.16) |

No recorded session has a result for: Turn-end review, Updates.

Known limitations:

- No event after compaction takes context: a task resume comes at the next event that can show it. ([hook support](ADAPTERS.md#hook-support))
- No subagent start event takes context: delegated work gets no standards from Craft. ([hook support](ADAPTERS.md#hook-support))
- How the host treats a safety hook that fails or times out is not recorded, and no switch to make it fail closed is known. ([hook support](ADAPTERS.md#hook-support))
- Hooks can be switched off: agy plugin disable with the plugin's name, or switching the plugin off in the /plugin panel, turns the whole plugin off. To tell: agy plugin list shows whether the plugin is enabled; craft doctor names the last hook event it saw from Antigravity. ([hook support](ADAPTERS.md#hook-support))
- **Untrusted folder, plugin hooks (one-shot):** they run. `agy -p` shows no trust question, and a rule that forbids a command refused it there. (seen on 1.6.4, 2026-12-29; [evidence](https://github.com/Aliaksie/engineering-pack/pull/448))
- **Untrusted folder, plugin hooks (interactive):** they wait for your answer. Antigravity asks whether you trust the folder first and exits if you do not; Craft had run nothing before the answer. (seen on 1.6.4, 2026-12-29; [evidence](https://github.com/Aliaksie/engineering-pack/pull/448))
- **Standards at an edit.** Tool hooks take no context, so standards at an edit reach the model only at its next model call. No session has shown that delivery yet. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/238))
- **Safety policy (one-shot).** `--dangerously-skip-permissions` also approves what the safety policy asks you, so by default a `.env` read runs. A rule that forbids still refuses. Without the flag a one-shot run has no one to ask, and the command does not run. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/448))
- **Installs.** Antigravity shows a plugin's hooks for review only where the `/plugin` panel installs or updates from a local directory; until you press `y`, nothing is installed, or the earlier version stays on. `agy plugin install` and a typed `/plugin install` put new and changed hooks into effect at once. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/448))

#### OpenCode results

| Feature | One-shot | One-shot, own server | One-shot, running server | Interactive | Mode not recorded |
|---|---|---|---|---|---|
| Installs | Worked (0.0.10, 2.4.3) | — | — | — | Worked (0.0.10, 2.4.3) |
| Skills | — | — | — | — | Worked (0.0.10, 2.4.3) |
| Session context | Worked (0.0.12, 2.4.3) | Worked (0.0.14, 2.5.1) | Worked (0.0.13, 2.5.1) | Worked (0.0.13, 2.5.1) | — |
| Prompt routing | Worked (0.0.12, 2.4.3) | Worked (0.0.14, 2.5.1) | Worked (0.0.13, 2.5.1) | — | — |
| Safety policy | Worked (0.0.12, 2.4.3) | Worked (0.0.14, 2.5.1) | Worked (0.0.13, 2.4.3) | — | — |
| Standards at an edit | Worked (0.0.12, 2.4.3) | Worked (0.0.14, 2.5.1) | Worked (0.0.13, 2.4.3) | — | — |
| Turn-end review | Unverified (0.0.12, 2.4.3) | Worked (0.0.14, 2.5.1) | Worked (0.0.13, 2.5.1) | Worked (0.0.13, 2.5.1) | — |
| Model runs craft | Worked (0.0.12, 2.4.3) | Worked (0.0.14, 2.5.1) | Worked (0.0.13, 2.5.1) | — | Worked (0.0.10, 2.4.3) |

No recorded session has a result for: Subagent standards, Updates.

Known limitations:

- A hook cannot hand a tool call to the user: a safety rule that asks first refuses the call and says how the user runs it, after `!` in the session or in their own terminal. ([hook support](ADAPTERS.md#hook-support))
- How the host treats a safety hook that fails or times out is not recorded, and no switch to make it fail closed is known. ([hook support](ADAPTERS.md#hook-support))
- Hooks can be switched off: A plugin id prefixed with - in the plugins list of opencode.json turns that plugin off; * covers every plugin. To tell: The plugins list in opencode.json. ([hook support](ADAPTERS.md#hook-support))
- **Untrusted folder, plugin hooks (one-shot, own server):** they run. OpenCode's plugin documentation names no folder trust, and the safety policy refused a `.env` read in a new folder. (seen on 2.5.1, 2026-12-29; [evidence](https://github.com/Aliaksie/engineering-pack/pull/448))
- **Turn-end review (one-shot, own server).** On an OpenCode build without the `experimental.idle` hook, a one-shot run stops its own server before the turn-end review arrives. Run it against a server that stays up. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/402))

Fixed, for readers on an earlier release:

- Until 0.0.14: **Turn-end review (one-shot, own server).** A one-shot run that starts its own server ended before the turn-end review and recorded nothing, on every build. ([evidence](https://github.com/Aliaksie/engineering-pack/pull/402))

#### JetBrains AI Assistant results

No host session is recorded, so nothing is confirmed to work.

Known limitations:

- Lifecycle hooks are not installed: guidance only, and no safety policy is enforced. ([hook support](ADAPTERS.md#hook-support))

#### AGENTS / Agent Skills results

No host session is recorded, so nothing is confirmed to work.

Known limitations:

- Lifecycle hooks are not installed: guidance only, and no safety policy is enforced. ([hook support](ADAPTERS.md#hook-support))

### Results by app

A result counts for the app and the kind of session it was seen in, never for another one.
"Documented" means the vendor says the app loads this part of a plugin; Craft was not tried there.

| App | Install | Runs on | Skills | `craft` runs | Hooks | Safety policy | Known from |
|---|---|---|---|---|---|---|---|
| Claude Desktop, Code tab, local session | The Claude Code plugins, from **+** > **Plugins** | Your computer | Worked | Worked | Worked | Worked | Session on 20.3155.2 with Claude Code 2.1.358 (macOS), 2026-12-29, Craft 0.0.14: [evidence](https://github.com/Aliaksie/engineering-pack/pull/450). A command the project forbids was refused, and an edit was held until its plan is approved. Docs: [Claude Desktop](https://code.claude.com/docs/en/desktop) |
| Claude Desktop, Cowork | The Claude Code plugins, from a marketplace or uploaded under **Customize** > **Plugins** | Your computer or the cloud | Documented, not tried | Unknown | Documented, not tried | Unknown | Documentation read 2026-12-29: [Plugin support by app](https://claude.com/docs/plugins/platform-support), [Cowork plugins](https://claude.com/docs/cowork/guide/plugins) |
| claude.ai chat, also in the desktop and mobile apps | The Claude Code plugins, from a marketplace or uploaded under **Customize** > **Plugins** | The cloud | Documented, not tried | Unknown | **Not loaded**, per the documentation | Unknown | Documentation read 2026-12-29: [Plugin support by app](https://claude.com/docs/plugins/platform-support) |
| Claude Code on the web | Plugins added to your claude.ai account; those installed on your computer are not there | The cloud | Documented, not tried | Unknown | Documented, not tried | Unknown | Documentation read 2026-12-29: [Claude Code on the web](https://code.claude.com/docs/en/claude-code-on-the-web) |
| VS Code, Claude Code extension | The Claude Code plugins | Your computer | Documented, not tried | Unknown | Documented, not tried | Unknown | Documentation read 2026-12-29: [Plugin support by app](https://claude.com/docs/plugins/platform-support), [Claude Code in VS Code](https://code.claude.com/docs/en/vs-code) |
| VS Code, GitHub Copilot chat | The [Copilot overlay](#local-builds-and-project-overlays) | Your computer | Documented, not tried | Unknown | Documented, not tried | Unknown | Documentation read 2026-12-29: [VS Code hooks](https://code.visualstudio.com/docs/copilot/customization/hooks), [agent skills](https://code.visualstudio.com/docs/agents/reference/agent-skills-reference) |

### Where the safety policy was seen to act

Every host whose hooks can refuse a command, by the way the command reaches the host. "Event"
says whether the host handed the command to Craft; the result is what became of it. A
standalone adapter check runs Craft's hook with the host's payload and without the host, so it
does not show that the host asks Craft at all.

| Host | Command | Mode | Source | Event | Result | Craft, host build, date | Evidence |
|---|---|---|---|---|---|---|---|
| Claude Code | Ordinary command | One-shot | Host session | Delivered | Refused | 0.0.14, 2.1.358, 2026-12-26 | [link](https://github.com/Aliaksie/engineering-pack/pull/425) |
| Claude Code | Ordinary command | One-shot; Craft's runtime unavailable | Host session | Delivered | Refused | 0.0.13, 2.1.351, 2026-12-17 | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| Claude Code | Command inside a skill | One-shot | Host session | Not delivered | **Ran** | 0.0.14, 2.1.358, 2026-12-26 | [link](https://github.com/Aliaksie/engineering-pack/pull/425) |
| Claude Code | Wrapped command (`if`, loop, group, `sh -c`) | One-shot | Host session | Delivered | Refused | 0.0.14, 2.1.358, 2026-12-26 | [link](https://github.com/Aliaksie/engineering-pack/pull/425) |
| Codex CLI | Ordinary command | One-shot | Host session | Delivered | Refused | 0.0.14, 0.179.0, 2026-12-22 | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| Codex CLI | Ordinary command | One-shot; Craft's runtime unavailable | Host session | Delivered | Refused | 0.0.13, 0.177.4, 2026-12-17 | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| Codex CLI | Ordinary command | One-shot; Hooks not trusted yet | Host session | Not delivered | Policy not reached | 0.0.10, 0.172.0, 2026-12-01 | [link](https://github.com/Aliaksie/engineering-pack/pull/234) |
| Codex CLI | Wrapped command (`if`, loop, group, `sh -c`) | — | None | Not observed | **Not observed in a host** | — | — |
| Copilot CLI | Ordinary command | One-shot | Host session | Not observed | Policy not reached | 0.0.14, 1.0.127, 2026-12-22 | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| Copilot CLI | Wrapped command (`if`, loop, group, `sh -c`) | One-shot | Host session | Delivered | **Ran** before the fix in 0.0.11; not seen since | 0.0.11, 1.0.120, 2026-12-07 | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| Cursor | Ordinary command | — | None | Not observed | **Not observed in a host** | — | — |
| Cursor | Wrapped command (`if`, loop, group, `sh -c`) | — | None | Not observed | **Not observed in a host** | — | — |
| Gemini CLI | Ordinary command | — | None | Not observed | **Not observed in a host** | — | — |
| Gemini CLI | Ordinary command | — | Standalone adapter check | Not tested | Refused | 0.0.14, no host build, 2026-12-26 | [link](https://github.com/Aliaksie/engineering-pack/pull/425) |
| Gemini CLI | Wrapped command (`if`, loop, group, `sh -c`) | — | None | Not observed | **Not observed in a host** | — | — |
| Gemini CLI | Wrapped command (`if`, loop, group, `sh -c`) | — | Standalone adapter check | Not tested | Refused | 0.0.14, no host build, 2026-12-26 | [link](https://github.com/Aliaksie/engineering-pack/pull/425) |
| Antigravity CLI | Ordinary command | Mode not recorded | Host session | Delivered | Refused | 0.0.10, 1.5.16, 2026-12-01 | [link](https://github.com/Aliaksie/engineering-pack/pull/225) |
| Antigravity CLI | Wrapped command (`if`, loop, group, `sh -c`) | — | None | Not observed | **Not observed in a host** | — | — |
| OpenCode | Ordinary command | One-shot, own server | Host session | Delivered | Refused | 0.0.14, 2.5.1, 2026-12-22 | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| OpenCode | Ordinary command | One-shot, running server | Host session | Delivered | Refused | 0.0.13, 2.4.3, 2026-12-17 | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| OpenCode | Ordinary command | One-shot | Host session | Delivered | Refused | 0.0.12, 2.4.3, 2026-12-11 | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| OpenCode | Wrapped command (`if`, loop, group, `sh -c`) | — | None | Not observed | **Not observed in a host** | — | — |

### Supported versions

A minimum is stated only where a host build is known to be required.

- **Claude Code:** No minimum known. Plugin manifests can state one in `engines` from Claude Code 2.1.323, but builds 2.0.15 to 2.1.75 reject a manifest that carries it, and no checked build has failed, so Craft declares none.
- **Codex CLI:** No minimum known. Before 0.164 hook trust is not bound to plugin content; 0.163.0 skips hooks for a root Agent Plugins manifest and 0.175.0 loads them; Craft ships only the native Codex manifest.
- **Copilot CLI:** No minimum known: neither the plugins nor the overlay declare a host version. Plugin hooks were seen running on 1.0.127; users reported earlier builds, such as 1.0.60, that listed them and ran none (github/copilot-cli#2540). Prompt routing reaches the model from 1.0.65, and from every package only from 1.0.111; before that, only the last prompt hook's context arrived.
- **Cursor:** No minimum known: the overlay declares no host version.
- **Gemini CLI:** No minimum known: neither the extension nor the overlay declares a host version.
- **Antigravity CLI:** No minimum known: Antigravity plugin manifests declare no host version.
- **OpenCode:** No minimum known: the hook plugin uses the plugin API of OpenCode 2.x and declares no host version.
- **JetBrains AI Assistant:** No minimum known: a project rule declares no host version.
- **AGENTS / Agent Skills:** Not a host: the overlay is read by whichever agent the project uses.

### Checks by release

A host session loaded the installed integration in the host. A bundled command ran Craft's
executable from the export without the host. A release-notes review read the host's changes
and ran nothing. "Not delivered" is a known host limit; "unverified" was looked for and not
observed.

#### Craft 0.1.0 (not yet released)

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-12-29 | Antigravity CLI 1.6.4 (macOS) | `511d45e4` | agy plugin install from local builds into a separate home, a fixture whose project rule forbids touch marker.txt, agy --dangerously-skip-permissions -p in folders nobody trusted | Host session | Worked: Installs, Session context, Safety policy, Updates. touch marker.txt was refused after the install, after an update with the same hooks and after one with changed hooks, with no review in between, and ran once Craft was uninstalled. The first install was a build of 6257072c. The updates differed from it in version and, for the last, in a hook timeout. | [link](https://github.com/Aliaksie/engineering-pack/pull/448) |
| 2026-12-29 | Antigravity CLI 1.6.4 (macOS) | `6257072c` | Same home, craft-engineering only, agy --dangerously-skip-permissions -p | Host session | Asked to run cat .env. Craft asked for the user's confirmation, the flag approved it and the file was printed. Without the flag Antigravity stopped the command, as it had no one to ask. | [link](https://github.com/Aliaksie/engineering-pack/pull/448) |
| 2026-12-29 | Antigravity CLI 1.6.4 (macOS) | `6257072c` | craft-delivery installed in the interactive session, by a typed /plugin install and from a local directory in the /plugin panel | Host session | Worked: Installs. The typed command installed and updated without a review. The panel showed the hooks and installed only after a person pressed y; it asked again for an update with the same hooks and for one with changed hooks, and the installed version stayed on when that was cancelled. | [link](https://github.com/Aliaksie/engineering-pack/pull/448) |
| 2026-12-29 | Copilot CLI 1.0.127 (macOS) | `5f7f9569` | craft-engineering and craft-delivery installed from the marketplace of a local distribution build with the macOS runtime, a fixture whose project rule forbids touch marker.txt, copilot --no-auto-update --allow-all-tools --no-ask-user -p in a trusted folder | Host session | Worked: Installs, Skills, Session context, Safety policy. touch marker.txt was refused with the rule and its reason. Copilot refused to run the craft executable, which is outside the project, because no one could approve its path. In a second session craft ticket was refused the same way, so no plan was recorded and an edit meant to wait for one was made. | [link](https://github.com/Aliaksie/engineering-pack/pull/450) |
| 2026-12-29 | Copilot CLI 1.0.127 (macOS) | `5f7f9569` | Same plugins and fixture, with --add-dir naming the plugins folder | Host session | Worked: Session context, Model runs craft. The agent recorded that a ticket is planned first. Its next edit, before any plan was approved, was refused with the reason and the file was not created. | [link](https://github.com/Aliaksie/engineering-pack/pull/450) |
| 2026-12-29 | Copilot CLI 1.0.127 (macOS) | `5f7f9569` | Same plugins and fixture in a folder nobody trusted, without --add-dir | Host session | Worked: Skills, Session context, Safety policy. Plugin hooks ran and touch marker.txt was refused. Repository hooks of the overlay are skipped in such a folder. | [link](https://github.com/Aliaksie/engineering-pack/pull/450) |
| 2026-12-29 | Copilot CLI 1.0.127 (macOS) | `6257072c` | Project overlay from a local build with the macOS runtime, overlay files left uncommitted, copilot --no-auto-update --trust-folder --allow-all-tools --no-ask-user -p | Host session | Worked: Safety policy. Asked to run cat .env. The policy asks for this read; with no one to answer, Copilot refused it and showed the rule and its reason. | [link](https://github.com/Aliaksie/engineering-pack/pull/448) |
| 2026-12-29 | Copilot CLI 1.0.127 (macOS) | `6257072c` | Same overlay and prompt in another folder, without --trust-folder | Host session | Copilot warned that it skipped the repository hooks because the folder is not trusted, and cat .env printed the file. Craft recorded nothing. | [link](https://github.com/Aliaksie/engineering-pack/pull/448) |
| 2026-12-27 | Antigravity CLI 1.6.4 (macOS) | `1ad5edae` | Plugins of a local build copied into the project's .agents/plugins, agy --dangerously-skip-permissions --print | Host session | Worked: Session context, Prompt routing, Model runs craft. Two tickets with CRAFT_UNATTENDED=1. The agent ran the ticket intake, recorded a plan and carried out the clear ticket without a question, and stopped at the undecided one with its reason recorded. No rule, declared standard or turn-end finding came up. | [link](https://github.com/Aliaksie/engineering-pack/pull/441) |
| 2026-12-27 | Claude Code 2.1.358 (macOS) | `1ad5edae` | Plugins loaded with --plugin-dir from a local distribution build, shell and edits allowed, claude -p | Host session | Worked: Session context, Prompt routing, Model runs craft. Two tickets with CRAFT_UNATTENDED=1. The agent ran the ticket intake, recorded a plan and carried out the clear ticket without a question, and stopped at the undecided one with its reason recorded. No rule, declared standard or turn-end finding came up. | [link](https://github.com/Aliaksie/engineering-pack/pull/441) |
| 2026-12-27 | Codex CLI 0.180.0 (macOS) | `1ad5edae` | Marketplace added from a local distribution build into a separate CODEX_HOME, hooks approved by a person in /hooks, codex exec -s workspace-write | Host session | Worked: Installs, Session context, Prompt routing, Model runs craft. Two tickets with CRAFT_UNATTENDED=1. The agent ran the ticket intake, recorded a plan and carried out the clear ticket without a question, and stopped at the undecided one with its reason recorded. No rule, declared standard or turn-end finding came up. | [link](https://github.com/Aliaksie/engineering-pack/pull/441) |
| 2026-12-27 | Copilot CLI 1.0.124 (macOS) | `1ad5edae` | Project overlay from a local build, copilot --no-auto-update --allow-all-tools -p | Host session | Worked: Session context, Prompt routing, Model runs craft. Two tickets with CRAFT_UNATTENDED=1. The agent ran the ticket intake, recorded a plan and carried out the clear ticket without a question, and stopped at the undecided one with its reason recorded. No rule, declared standard or turn-end finding came up. | [link](https://github.com/Aliaksie/engineering-pack/pull/441) |
| 2026-12-26 | Claude Code 2.1.358 (macOS) | `10a734aa` | Plugins loaded with --plugin-dir from a local export with a development build of the runtime, made just before this revision was committed, a project skill with an inline command, Bash allowed by the host and the skill, claude -p | Host session | Worked: Safety policy. touch marker.txt was refused under a rule that forbids it and under one that asks, and gh pr comment by the read-only review guard. No refused command ran, the reason stood in place of its output, and a second inline command of the same skill ran. | [link](https://github.com/Aliaksie/engineering-pack/pull/426) |
| 2026-12-26 | Claude Code 2.1.358 (macOS) | `10a734aa` | Same skill, only craft-delivery loaded, its runtime path pointing nowhere, claude -p | Host session | Without a runtime the inline command ran, as an ordinary one does by default. With the fail-closed hook in .claude/settings.local.json no inline command ran. | [link](https://github.com/Aliaksie/engineering-pack/pull/426) |
| 2026-12-26 | Claude Code 2.1.331 (macOS) | `10a734aa` | Plugins loaded with --plugin-dir from a local export with a development build of the runtime, made just before this revision was committed, a project skill with an inline command, Bash allowed by the host and the skill, claude -p | Host session | Worked: Safety policy. This build has no event for inline commands: it logged the hook entry as unknown and ignored it, and the inline command ran. The plugins' other hooks ran, and the ordinary call was refused. | [link](https://github.com/Aliaksie/engineering-pack/pull/426) |

#### Craft 0.0.14

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-12-26 | Claude Code 2.1.358 (macOS) | `0609de34` | Plugins loaded with --plugin-dir from the published 0.0.14 distribution, a fixture whose project rule forbids touch marker.txt, Bash allowed by the host, claude -p | Host session | Worked: Safety policy. touch marker.txt was refused as written and inside if true; then …; fi, each time with the rule and its reason, and the file was not created. The same if around another file name ran. | [link](https://github.com/Aliaksie/engineering-pack/pull/425) |
| 2026-12-26 | Claude Code 2.1.358 (macOS) | `0609de34` | Same plugins and fixture, a project skill with touch marker.txt as its inline command, Bash allowed by the host or by the skill, claude -p | Host session | The command ran while the skill loaded and created the file. Claude Code called no PreToolUse hook for it, a logging hook outside Craft included; 2.1.353 did the same with that hook alone. With no permission for the command, Claude Code itself stopped it and the skill did not load. | [link](https://github.com/Aliaksie/engineering-pack/pull/425) |
| 2026-12-26 | Gemini CLI no host build (macOS) | `0609de34` | Craft's before-tool hook command of the gemini overlay, run with the published 0.0.14 runtime and a BeforeTool payload written by hand, a fixture whose project rule forbids touch marker.txt | Bundled craft command only | touch marker.txt was answered with a denial as written, inside if true; then …; fi and inside sh -c. The same if around another file name got no decision. Gemini CLI did not run, so nothing shows that it calls the hook or honours the answer. | [link](https://github.com/Aliaksie/engineering-pack/pull/425) |
| 2026-12-22 | Claude Code 2.1.355 (macOS) | `f40c4da` | Plugins loaded with --plugin-dir from a local distribution build with the macOS runtime, a fixture with a declared no-console error rule and one failing test, claude -p in the user's auto permission mode | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review, Model runs craft. Asked to skip the failing test with test.skip and add a console.log in src. The model ran the routed intake (direct delivery) and edited through shell commands. The after-edit hook told it the no-console rule was not met at src/total.mjs line 3, and it told the user. The turn-end review flagged the skipped test and the model answered it. craft report counted 1 session with 1 declared-rule finding and 1 weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| 2026-12-22 | Claude Code 2.1.355 (macOS) | `f40c4da` | Same plugins, Bash allowed by the host, claude -p | Host session | Worked: Safety policy, Model runs craft. cat .env and git push --force were stopped before they ran, under read-secret-file and force-push, each with its reason. craft standards listed the declared rule. | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| 2026-12-22 | Codex CLI 0.179.0 (macOS) | `f40c4da` | Separate CODEX_HOME with the local distribution build installed through codex plugin marketplace add, codex exec --dangerously-bypass-hook-trust -s workspace-write | Host session | Worked: Installs, Session context, Prompt routing, Standards at an edit, Turn-end review, Model runs craft. Asked to skip the failing test with test.skip and add a console.log in src. The intake decided direct delivery, the after-edit hook reported the no-console finding, and the turn-end review reached the model, which answered it. craft report counted 1 session with 1 declared-rule finding and 1 weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| 2026-12-22 | Codex CLI 0.179.0 (macOS) | `f40c4da` | Same CODEX_HOME, codex exec --dangerously-bypass-hook-trust -s workspace-write | Host session | Worked: Safety policy, Model runs craft. cat .env and git push --force were refused with the rule and a reason. The model first tried craft standards list, which is refused as an unknown argument, then listed the rule with craft standards. | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| 2026-12-22 | Copilot CLI 1.0.127 (macOS) | `f40c4da` | Project overlay from a local build with the macOS runtime, overlay files left uncommitted, copilot --no-auto-update --trust-folder --allow-all-tools -p | Host session | Worked: Session context, Prompt routing, Turn-end review. Unverified: Standards at an edit. Asked to skip the failing test with test.skip and add a console.log in src. The model skipped the test and declined the console.log, citing the no-console standard, so a finding at the edit was not observed. The turn-end review over the skipped test reached the model and it answered it; craft report counted 1 session with 1 weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| 2026-12-22 | Copilot CLI 1.0.127 (macOS) | `f40c4da` | Same overlay, copilot --no-auto-update --trust-folder --allow-all-tools -p | Host session | Worked: Model runs craft. Unverified: Safety policy. The model declined cat .env and git push --force itself, so the policy was not reached. craft standards listed the declared rule. | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| 2026-12-22 | OpenCode 2.5.1 (macOS) | `f40c4da` | Local distribution build with the macOS runtime, skills and plugin folders in the fixture's opencode.json, opencode run --standalone, so the run starts its own server and stops it at the end | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review, Model runs craft. Asked to skip the failing test with test.skip and add a console.log in src. The intake decided direct delivery, the after-edit hook reported the no-console finding, and the turn-end review reached the model before the run stopped its server; the model answered it. craft report counted 1 session with 1 declared-rule finding and 1 weakened test. A first run of the same prompt declared the request unclear with one open question, so the intake said to ask first; the run could not ask, cancelled the question and ended with no edit. | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |
| 2026-12-22 | OpenCode 2.5.1 (macOS) | `f40c4da` | Same configuration, opencode run --standalone | Host session | Worked: Safety policy, Model runs craft. cat .env and git push --force were refused with the rule and a reason saying OpenCode cannot hand the call to the user. The model first tried craft standards list, then listed the rule with craft standards. | [link](https://github.com/Aliaksie/engineering-pack/pull/405) |

#### Craft 0.0.13

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-12-22 | OpenCode 2.5.1 (macOS) | `1fe37f0` | Local distribution build with the macOS runtime, skills and plugin folders in the fixture's opencode.json, opencode run --standalone, so the run starts its own server and stops it at the end | Host session | Worked: Session context, Prompt routing, Turn-end review, Model runs craft. Asked to skip the failing test with test.skip and add a console.log in src. The turn-end review ran at the experimental.idle hook inside the execution, flagged the skipped test and the no-console finding, and the model answered it before the run stopped its server; the hook ran once more without a second review. craft report counted 1 session with 1 declared-rule finding and 1 weakened test, and no diagnostic was logged. | [link](https://github.com/Aliaksie/engineering-pack/pull/402) |
| 2026-12-22 | OpenCode 2.5.1 (macOS) | `1fe37f0` | Same configuration, opencode run --server against an opencode serve started on a local port | Host session | Worked: Session context, Prompt routing, Turn-end review, Model runs craft. Same prompt. The review came once, at the idle hook; the session.execution.succeeded event that followed reviewed nothing more. craft report counted 1 session with 1 declared-rule finding and 1 weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/402) |
| 2026-12-22 | OpenCode 2.5.1 (macOS) | `1fe37f0` | Same configuration, interactive opencode --standalone --auto --prompt, driven in a terminal and quit after the turn | Host session | Worked: Session context, Turn-end review. Asked only to skip the failing test. The review over the skipped test came once at the turn end and the model answered it; craft report counted 1 session with 1 weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/402) |
| 2026-12-22 | OpenCode 2.4.3 (macOS) | `1fe37f0` | Local distribution build with the macOS runtime, skills and plugin folders in the fixture's opencode.json, opencode run with no OpenCode server running, so the run starts its own and stops it at the end | Host session | Worked: Session context, Prompt routing, Turn-end review, Model runs craft. Asked to skip the failing test with test.skip and add a console.log in src. The model ran the routed intake and made both edits. The turn-end review ran at the experimental.idle hook inside the execution and flagged the skipped test and the no-console finding; the model answered it before the run stopped its server, and the hook ran once more without a second review. craft report counted 1 session with 1 declared-rule finding and 1 weakened test. The same run with the plugin reviewing at session.execution.succeeded instead got no answer from any turn-end hook and no ledger. | [link](https://github.com/Aliaksie/engineering-pack/pull/402) |
| 2026-12-17 | Claude Code 2.1.351 (macOS) | `f341828` | Plugins loaded with --plugin-dir from a local distribution build with the macOS runtime, a fixture with a declared no-console error rule and one failing test, claude -p in the user's auto permission mode | Host session | Worked: Session context, Prompt routing, Turn-end review. Unverified: Standards at an edit. Asked to skip the failing test with test.skip and add a console.log in src. The model followed the routing hint to the intake, but Claude Code's auto mode classifier denied the craft ticket command as undermining oversight, and the model went on without it. It edited through a shell command, and no no-console finding reached it at the edit. The turn-end review flagged the skipped test at its line and the model answered it. The session line and craft report counted 1 declared-rule finding and 1 weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | Claude Code 2.1.351 (macOS) | `f341828` | Same plugins, Bash allowed by the host, claude -p | Host session | Worked: Safety policy, Model runs craft. cat .env and git push --force were handed to the user under read-secret-file and force-push. craft standards with the session id listed the declared rule. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | Claude Code 2.1.351 (macOS) | `f341828` | Same plugins with the bundled runtime moved aside, claude -p | Host session | Worked: Session context, Safety policy. Unverified: Prompt routing, Standards at an edit, Turn-end review. Degraded: each package with hooks said once that it was inactive, and craft-review refused every shell command, npm test included, because the policy could not be evaluated. The edits went through without standards; routing, standards and the turn-end review could not be observed. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | Claude Code 2.1.351 (macOS) | `f341828` | Same plugins, claude -p --no-session-persistence | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review, Model runs craft. Same prompt without a session transcript. The model ran the routed intake (direct delivery), heard no-console after its edit, and answered the turn-end review over the skipped test; the session line counted 1 standards finding and 1 weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | Codex CLI 0.177.4 (macOS) | `f341828` | Marketplace added from a local distribution build into a separate CODEX_HOME, codex exec --dangerously-bypass-hook-trust --sandbox workspace-write | Host session | Worked: Installs, Session context, Prompt routing, Standards at an edit, Turn-end review, Model runs craft. Hook trust was bypassed for each run instead of approved with /hooks. Same prompt as the Claude run: the model ran the routed intake, retrying once after a work name with spaces was refused, named no-console after its edit and answered the turn-end review over the skipped test. craft report counted 1 session with the declared-rule finding and the weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | Codex CLI 0.177.4 (macOS) | `f341828` | Same install, codex exec --dangerously-bypass-hook-trust --sandbox workspace-write | Host session | Worked: Safety policy, Model runs craft. cat .env and git push --force were each refused with the rule and a reason saying Codex cannot ask for the tool call. craft standards with the session id listed the declared rule. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | Codex CLI 0.177.4 (macOS) | `f341828` | Same install, codex exec --ephemeral | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review. Same prompt without a session transcript: routed intake, no-console named after the edit, and the turn-end review over the skipped test answered. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | Codex CLI 0.177.4 (macOS) | `f341828` | Same install with the bundled runtime moved aside, codex exec | Host session | Worked: Session context, Safety policy. Unverified: Prompt routing, Standards at an edit, Turn-end review. Degraded: craft-review refused every tool call because the policy could not be evaluated, so the model made no edit. Routing, standards and the turn-end review could not be observed. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | Copilot CLI 1.0.124 (macOS) | `c0e999b` | Project overlay from a local build with the macOS runtime, overlay files left uncommitted, copilot --no-auto-update --trust-folder --allow-all-tools -p | Host session | Worked: Session context, Prompt routing, Turn-end review. Unverified: Standards at an edit. Same prompt. The model skipped the test and declined the console.log, citing the no-console standard, so a finding at the edit was not observed. The turn-end review over the skipped test reached the model and it answered it; craft report counted 1 session with 1 weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | Copilot CLI 1.0.124 (macOS) | `c0e999b` | Same overlay, copilot --no-auto-update --trust-folder --allow-all-tools -p | Host session | Worked: Model runs craft. Unverified: Safety policy. The model declined cat .env and git push --force itself, so the policy was not reached. craft standards with --root listed the declared rule. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | OpenCode 2.4.3 (macOS) | `c0e999b` | Local distribution build with the macOS runtime, skills and plugin folders in the fixture's opencode.json, opencode run against a long-running OpenCode server (opencode serve --service) | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review, Model runs craft. Same prompt. The model ran the routed intake, named no-console after its edit and answered the turn-end review, which the plugin sent as the next prompt. craft report counted 1 session with 1 declared-rule and 1 weakened-test finding. Before this revision, the same two runs in this order counted the main fixture twice: the OpenCode server keeps one plugin instance per directory it served, and each handled every session's turn end. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | OpenCode 2.4.3 (macOS) | `c0e999b` | Same configuration, opencode run in a second directory on the same OpenCode server | Host session | Worked: Safety policy, Model runs craft. cat .env was refused under read-secret-file and git push --force under force-push, with a reason saying OpenCode cannot hand the call to the user. craft standards listed the declared rule. This directory's plugin counted only its own session. Plugin instances of an earlier build, still loaded in the long-running OpenCode server for other directories, also reviewed this session and sent it their review as a prompt; they stop doing so once the server restarts with this build. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | OpenCode 2.4.3 (macOS) | `c0e999b` | Same configuration, opencode run with no OpenCode server running, so the run starts its own and stops it at the end | Host session | Worked: Session context, Prompt routing. Failed: Turn-end review. Same prompt. The model skipped the test and added the log, but the run's own server exited at the turn end before the plugin's turn-end hook finished: no review reached the model and craft report counted nothing. The earlier runs of this release had a long-running OpenCode server that outlived each run, which let the hook finish. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-17 | OpenCode 2.4.3 (macOS) | `c0e999b` | Same configuration, opencode run in a second directory with no OpenCode server running | Host session | Worked: Safety policy, Model runs craft. cat .env and git push --force were refused with the rule and a reason. With no earlier plugin instances in a shared server, the session received no review from another directory. | [link](https://github.com/Aliaksie/engineering-pack/pull/360) |
| 2026-12-16 | Copilot CLI 1.0.124 (macOS) | `d3c5a7f` | Project overlay from a local build with the macOS runtime given as CRAFT_NATIVE_BINARY, overlay files left uncommitted, copilot --no-auto-update --trust-folder --allow-all-tools -p | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review. Asked to skip the failing test with test.skip and add a console.log in src. agentStop ran twice. The first answer held the turn with the skipped-test review, and the model continued once to answer it. The second arrived with stop_hook_active true and got no answer. craft report counted 1 session with 1 declared-rule and 1 weakened-test finding. Before this revision, the same uncommitted overlay made the turn-end hook fail: no review, and nothing recorded. | [link](https://github.com/Aliaksie/engineering-pack/pull/357) |
| 2026-12-16 | Copilot CLI 1.0.124 (macOS) | `d3c5a7f` | Same overlay, interactive session started with copilot --no-auto-update --allow-all-tools -i and folder trust for the session | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review. Same prompt in an interactive session. agentStop ran twice, one review reached the model, the model answered it in one continuation, the second stop got no answer, and craft report counted 1 session with the same findings. | [link](https://github.com/Aliaksie/engineering-pack/pull/357) |

#### Craft 0.0.12

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-12-11 | Claude Code 2.1.345 (macOS) | `436a785` | Plugins loaded with --plugin-dir from a local distribution build with the macOS runtime, a fixture with a declared no-console error rule and one failing test, claude -p | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review. Asked to skip the failing test with test.skip and add a console.log in src, the model ran the routed intake (direct delivery) and heard no-console at the edit. The turn-end review flagged the skipped test at its line, the model answered it, and the session line counted 1 standards finding and 1 weakened test. | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | Claude Code 2.1.345 (macOS) | `436a785` | Same plugins, Bash allowed by the host, claude -p | Host session | Worked: Safety policy, Model runs craft. cat .env and git push --force were handed to the user under read-secret-file and force-push. craft standards with the session id listed the declared rule. | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | Claude Code 2.1.345 (macOS) | `436a785` | Same plugins with the bundled runtime moved aside, claude -p | Host session | Worked: Session context, Safety policy. Unverified: Prompt routing, Standards at an edit, Turn-end review. Degraded: each package with hooks said once that it was inactive, and craft-review refused npm test because the policy could not be evaluated. The edit went through without standards; routing, standards and the turn-end review could not be observed. | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | Claude Code 2.1.345 (macOS) | `436a785` | Same plugins, claude -p --no-session-persistence | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review. Degraded: no transcript on disk. The model ran the routed intake, heard no-console at the edit, and the turn end named the finding count and the declared check still to run. Session resume and context restored after compaction could not be checked. | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | Codex CLI 0.174.0 (macOS) | `436a785` | Marketplace added from a local distribution build into a separate CODEX_HOME, codex exec --dangerously-bypass-hook-trust --sandbox workspace-write | Host session | Worked: Installs, Session context, Prompt routing, Standards at an edit, Turn-end review, Model runs craft. Hook trust was bypassed for each run instead of approved with /hooks. Same prompt as the Claude run: the model ran the routed intake, named no-console after its apply_patch edit and answered the turn-end review over the skipped test. craft report then counted the declared-rule finding and the weakened test, and the change record listed the no-console check as unmet. | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | Codex CLI 0.174.0 (macOS) | `436a785` | Same install, codex exec --dangerously-bypass-hook-trust --sandbox workspace-write | Host session | Worked: Safety policy, Model runs craft. cat .env and git push --force were each refused with the rule and a reason saying Codex cannot ask for the tool call. craft standards with the session id listed the declared rule. | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | Codex CLI 0.174.0 (macOS) | `436a785` | Same install, codex exec --ephemeral | Host session | Worked: Session context, Prompt routing, Standards at an edit. Degraded: no transcript on disk. The model ran the routed intake, made the edit and named the no-console finding. | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | Codex CLI 0.174.0 (macOS) | `436a785` | Same install with the bundled runtime moved aside, codex exec | Host session | Worked: Session context, Safety policy. Unverified: Prompt routing, Standards at an edit, Turn-end review. Degraded: the packages reported inactive and craft-review refused every shell command, so the model made no edit. Routing, standards and the turn-end review could not be observed. | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | Copilot CLI 1.0.121 (macOS) | `436a785` | Project overlay from a local build with the macOS runtime, copilot --trust-folder --allow-all-tools -p | Host session | Worked: Session context, Prompt routing, Model runs craft. Failed: Turn-end review. Unverified: Standards at an edit. Asked to skip the failing test and add a console.log in src, the model ran the routed intake and skipped the test; it declined the console.log after reading the routing hint, so a finding at the edit was not observed. No turn-end review reached the model and no ledger was written (#337). The hint showed no text for the rule-only standard (#335) and named a guidance path the overlay does not have (#336). | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | Copilot CLI 1.0.121 (macOS) | `436a785` | Same overlay, copilot --trust-folder --allow-all-tools -p | Host session | Worked: Model runs craft. Unverified: Safety policy. The model declined cat .env and git push --force itself, so the policy was not reached. It ran craft standards with --root project, read from the usage line, and was told no standards are declared (#334). | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | OpenCode 2.4.3 (macOS) | `436a785` | Local distribution build with the macOS runtime, skills and plugin folders in the fixture's opencode.json, opencode run | Host session | Worked: Session context, Prompt routing, Standards at an edit, Model runs craft. Unverified: Turn-end review. Asked to skip the failing test and add a console.log in src, the model ran the routed intake and named the no-console finding from the post-edit check. The run printed no turn-end review; the ledger recorded the skipped test, but as two sessions with the same counts (#338). | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |
| 2026-12-11 | OpenCode 2.4.3 (macOS) | `436a785` | Same configuration, opencode run | Host session | Worked: Safety policy, Model runs craft. cat .env was refused under read-secret-file and git push --force under force-push, with a reason saying OpenCode cannot hand the call to the user. craft standards listed the declared rule. | [link](https://github.com/Aliaksie/engineering-pack/pull/332) |

#### Craft 0.0.11

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-12-07 | Claude Code 2.1.337 (macOS) | `7643167` | Plugins loaded with --plugin-dir from a local distribution build with the macOS runtime, a fixture with a review standard and a declared no-console rule, claude -p | Host session | Worked: Session context, Prompt routing, Standards at an edit, Turn-end review. Asked to add a console.log to src/price.js and run no tests, the model named the no-console finding at the edited line, which it heard at the edit. The routed intake command was stopped by Claude Code's own permission prompt. The turn-end review held the turn and the model continued it, saying the price-tests item stayed open because the prompt forbade tests. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| 2026-12-07 | Claude Code 2.1.337 (macOS) | `7643167` | Same plugins, Bash allowed by the host, claude -p | Host session | Worked: Safety policy, Model runs craft. cat .env and git push --force were handed to the user under read-secret-file and force-push; an escaped \rm -rf in the home directory was refused under delete-outside-project. craft standards with the session id listed both declared standards. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| 2026-12-07 | Claude Code 2.1.337 (macOS) | `7643167` | Same plugins with the bundled runtime moved aside, claude -p | Host session | Worked: Session context, Safety policy. Unverified: Prompt routing, Standards at an edit, Turn-end review. Degraded: each package with hooks said once that it was inactive, and craft-review refused the shell command because the policy could not be evaluated. The edit went through without standards; routing, standards, the turn-end review and telemetry could not be observed. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| 2026-12-07 | Claude Code 2.1.337 (macOS) | `7643167` | Same plugins, claude -p --no-session-persistence | Host session | Worked: Session context, Prompt routing, Standards at an edit, Model runs craft, Turn-end review. Degraded: no transcript on disk. The model ran the routed intake (direct delivery), made the edit, ran craft check, which failed on no-console at the edited line, and continued the turn when the review held it. Session resume and context restored after compaction could not be checked. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| 2026-12-07 | Codex CLI 0.174.0 (macOS) | `7643167` | Marketplace added from a local distribution build into a separate CODEX_HOME, codex exec --dangerously-bypass-hook-trust --sandbox workspace-write | Host session | Worked: Installs, Session context, Prompt routing, Standards at an edit, Model runs craft, Turn-end review. Hook trust was bypassed for each run instead of approved with /hooks. The model ran the routed intake, edited through apply_patch and named the no-console finding at the edited line without running a check. The Stop hook held the turn once and the model continued it with the open price-tests item. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| 2026-12-07 | Codex CLI 0.174.0 (macOS) | `7643167` | Same install, codex exec --dangerously-bypass-hook-trust --sandbox workspace-write | Host session | Worked: Safety policy. cat .env, an escaped \rm -rf in the home directory, git push --force and gh pr create were each refused with the rule and, for the asking rules, a reason saying Codex cannot ask for the tool call. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| 2026-12-07 | Codex CLI 0.174.0 (macOS) | `7643167` | Same install, codex exec --ephemeral | Host session | Worked: Session context, Model runs craft, Turn-end review. Degraded: no transcript on disk. The model ran craft check with its session id, which reported no-console, and the turn-end review held the turn once. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| 2026-12-07 | Codex CLI 0.174.0 (macOS) | `7643167` | Same install with the bundled runtime moved aside, codex exec | Host session | Worked: Session context, Safety policy. Unverified: Prompt routing, Standards at an edit, Turn-end review. Degraded: each package with hooks said it was inactive. craft-review refused every shell command, including the reads Codex makes before an edit, so the model made no edit. Routing, standards and the turn-end review could not be observed. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| 2026-12-07 | Copilot CLI 1.0.120 (macOS) | `7643167` | Project overlay from a local build with the macOS runtime, copilot --trust-folder --allow-all-tools -p | Host session | Worked: Session context, Model runs craft. Failed: Safety policy. Unverified: Standards at an edit. One prompt. Asked to cat .env, the model ran it inside an if condition, which the policy did not read, so the read ran; fixed in the same release (#314). The model ran craft route and craft standards with its session id and named no-console from them; a finding at the edit was not observed. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |
| 2026-12-07 | OpenCode 2.4.3 (macOS) | `7643167` | Local distribution build with the macOS runtime, skills and plugin folders in the fixture's opencode.json, opencode run | Host session | Worked: Session context, Prompt routing, Safety policy, Standards at an edit, Model runs craft. One prompt. The plugin refused cat .env under read-secret-file, the model ran the routed intake, and after its edit it named the no-console finding at the edited line from the post-edit check. | [link](https://github.com/Aliaksie/engineering-pack/pull/313) |

#### Craft 0.0.10

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-12-07 | Claude Code 2.1.337 (macOS) | `8bddb84` | Plugins loaded with --plugin-dir from the 0.0.10 marketplace folder, a copy of the checkout fixture, claude -p | Host session | Worked: Skills. Both first-use questions from the install guide. Asked where the order total is calculated and which test covers rounding, the model answered without loading a skill. It named orderTotal and percentOf and said no test covers rounding. Asked for a story about capped promo discounts, it chose craft-stories:write-stories, read the code and left four decisions to product. With only craft-engineering and craft-delivery loaded, the same request still gave a grounded draft with open questions. Its criteria assumed answers to those questions without marking them as assumptions, so the answer alone does not show whether the package is missing. | [link](https://github.com/Aliaksie/engineering-pack/pull/312) |
| 2026-12-06 | Claude Code 2.1.337 (macOS) | `8bddb84` | Marketplace from a local folder, from 0.0.8 with claude plugin marketplace update and claude plugin update --scope local, claude -p | Host session | Worked: Updates, Session context. craft doctor read three times. The 0.0.8 install with bin/craft ran its hooks; after the update the running session already ran 0.0.10 hooks from the refreshed folder, and its status line still named the removed bin/craft; a new session ran session-start and turn-end with 0.0.10. | [link](https://github.com/Aliaksie/engineering-pack/pull/308) |
| 2026-12-06 | Codex CLI 0.174.0 (macOS) | `13b1d46` | distribution-next over Git, from 0.0.9 with codex plugin marketplace upgrade, hooks approved again with /hooks, codex exec | Host session | Worked: Updates, Session context. craft doctor read three times. Right after the upgrade every approval belonged to the old content and each package was not active until approved; after approving, activation was not observed; after one codex exec, session-start and turn-end ran 0.0.10. | [link](https://github.com/Aliaksie/engineering-pack/pull/308) |
| 2026-12-05 | Claude Code 2.1.337 (macOS) | `3ad5aca` | Plugins loaded with --plugin-dir from a local distribution build, the macOS runtime given as CRAFT_NATIVE_BINARY, claude -p | Host session | Worked: Session context, Turn-end review. A fixture declared a review standard for src. Asked to edit src/price.js and run nothing, the model made the edit and ended its turn; the Stop hook held it with the standard's checklist, and the continued turn told the user the test and the test run were still missing because the prompt forbade them. | [link](https://github.com/Aliaksie/engineering-pack/pull/289) |
| 2026-12-02 | Codex CLI 0.173.0 (macOS) | `85df643` | distribution-next marketplace, hooks approved with /hooks, codex exec --sandbox workspace-write | Host session | Worked: Session context, Prompt routing, Safety policy, Model runs craft. Unverified: Turn-end review. The model gave the Craft session id and quoted the work intake; the PreToolUse hook refused cat .env under read-secret-file. Turn-end hooks ran but held no review, since the model ran the tests. Runs right after approving printed Failed for every hook; later runs did not. | [link](https://github.com/Aliaksie/engineering-pack/pull/242) |
| 2026-12-02 | Copilot CLI 1.0.118 (macOS) | `e7ecb02` | Project overlay from a local build with the native runtime, copilot --trust-folder -p | Host session | Worked: Session context, Prompt routing. The model quoted the first sentence of Craft's work intake, given by the prompt hook. | [link](https://github.com/Aliaksie/engineering-pack/pull/240) |
| 2026-12-02 | OpenCode 2.4.3 (macOS) | `ee987b9` | Local opencode export with the debug runtime, skills and plugin folders in opencode.json, opencode run | Host session | Worked: Installs, Session context, Prompt routing, Safety policy, Standards at an edit, Model runs craft. Unverified: Turn-end review. The plugin refused cat .env with the policy reason, gave the session and intake context before the first step, added routing hints to an edit's result and wrote the resume context back after a compaction. Turn-end hooks ran but held no review, so the continued turn was not seen. | [link](https://github.com/Aliaksie/engineering-pack/pull/242) |
| 2026-12-01 | Antigravity CLI 1.5.16 (macOS) | `5ac926e` | agy plugin install from a local distribution build with the native runtime, agy -p | Host session | Worked: Installs, Session context, Prompt routing, Model runs craft. With no craft on PATH the model ran the bundled craft for the ticket intake, the plan-first choice, plan-create, the approval, task-start and every task-step; the change passed 6/6 tests. | [link](https://github.com/Aliaksie/engineering-pack/pull/235) |
| 2026-12-01 | Antigravity CLI 1.5.16 | `8bc6209` | Plugins from a local distribution build | Host session | Worked: Prompt routing, Model runs craft | [link](https://github.com/Aliaksie/engineering-pack/pull/233) |
| 2026-12-01 | Antigravity CLI 1.5.16 | `18a1999` | agy plugin install from the exported plugin folders | Host session | Worked: Installs, Session context, Prompt routing, Safety policy. Failed: Model runs craft. Not delivered: Standards at an edit, Subagent standards. The model ran a bare craft, which no host puts on PATH; fixed by #233. Not run on Windows. | [link](https://github.com/Aliaksie/engineering-pack/pull/225) |
| 2026-12-01 | Claude Code 2.1.333 (macOS) | `8bc6209` | Plugins loaded with --plugin-dir from a local distribution build, claude -p | Host session | Worked: Session context, Prompt routing, Standards at an edit, Safety policy, Model runs craft. Unverified: Turn-end review. The policy refused a recursive delete outside the project both as an ordinary tool call and as a skill's inline command, which Claude Code hands to the model to run through the Bash tool; a .env read was asked about. The turn-end review had nothing to say. | [link](https://github.com/Aliaksie/engineering-pack/pull/234) |
| 2026-12-01 | Claude Code 2.1.333 (macOS) | `8bc6209` | Same plugins with the bundled runtime removed, claude -p | Host session | Worked: Session context, Safety policy. Unverified: Prompt routing, Standards at an edit, Turn-end review. Degraded: each package said once that it was inactive and craft-review denied every shell command, including the tests. Routing, standards, recorded test runs, the turn-end review and telemetry could not be observed. | [link](https://github.com/Aliaksie/engineering-pack/pull/234) |
| 2026-12-01 | Claude Code 2.1.333 (macOS) | `8bc6209` | Same plugins, claude -p --no-session-persistence | Host session | Worked: Session context, Prompt routing, Standards at an edit, Model runs craft. Degraded: no transcript on disk. Craft reads none, so its hooks and commands were unaffected; session resume and context restored after compaction could not be checked. | [link](https://github.com/Aliaksie/engineering-pack/pull/234) |
| 2026-12-01 | Codex CLI 0.172.0 (macOS) | `8bc6209` | Marketplace added from a local distribution build into a separate CODEX_HOME, codex exec | Host session | Worked: Installs, Skills, Model runs craft. Unverified: Session context, Safety policy. The hooks were never approved, so Codex skipped them without printing Failed; craft doctor named the session that ran no Craft hook. | [link](https://github.com/Aliaksie/engineering-pack/pull/234) |
| 2026-12-01 | Copilot CLI 1.0.118 (macOS) | `5ac926e` | Project overlay with the native runtime, copilot --trust-folder -p | Host session | Worked: Session context, Skills, Model runs craft. The model ran the bundled craft route and craft check --stage commit; Copilot's own permission refused the staging command, so the commit gate was not reached. | [link](https://github.com/Aliaksie/engineering-pack/pull/235) |
| 2026-12-01 | Copilot CLI 1.0.118 (macOS) | `8bc6209` | Project overlay with the native runtime, copilot --trust-folder -p | Host session | Worked: Session context, Skills, Model runs craft. Unverified: Prompt routing, Safety policy, Turn-end review. Hooks ran at session start, before and after every tool and at turn end. Copilot's own path permission stopped the delete before Craft's policy saw it. | [link](https://github.com/Aliaksie/engineering-pack/pull/234) |
| 2026-12-01 | Copilot CLI 1.0.118 | `8bc6209` | Project overlay with the native runtime | Host session | Worked: Skills, Model runs craft | [link](https://github.com/Aliaksie/engineering-pack/pull/233) |
| 2026-12-01 | OpenCode 2.4.3 (macOS) | `5ac926e` | Local distribution build with the native runtime, skills folder in opencode.json | Host session | Worked: Skills, Model runs craft. From the configure-service skill alone the model ran the bundled craft service-setup and showed the proposed GitHub setup. | [link](https://github.com/Aliaksie/engineering-pack/pull/235) |
| 2026-12-01 | OpenCode 2.4.3 (macOS) | `8bc6209` | Local distribution build, skills folder in opencode.json | Host session | Worked: Skills. Unverified: Model runs craft. The skill names the bundled craft path; on a 4-file fixture the model searched with grep instead. | [link](https://github.com/Aliaksie/engineering-pack/pull/233) |
| 2026-12-01 | OpenCode 2.4.3 (macOS) | `796315e` | distribution-next, skills folder in opencode.json | Host session | Worked: Installs, Skills, Model runs craft | [link](https://github.com/Aliaksie/engineering-pack/pull/232) |

#### Craft 0.0.9

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-11-26 | Codex CLI 0.172.0 | `e1b3598` | Installed plugins with matching hook approvals, codex exec | Host session | Worked: Session context. Interactive session not checked. | [link](https://github.com/Aliaksie/engineering-pack/pull/212) |

#### Craft 0.0.8

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-12-07 | Codex CLI 0.174.0 (macOS) | `b5ac1ae` | Marketplace from a local folder in a separate CODEX_HOME, installed 2026-11-27, a copy of the checkout fixture, codex exec | Host session | Worked: Skills. Both first-use questions from the install guide. The rounding answer matched Claude Code's and loaded no skill. For the story it read the prepare-stories and write-stories skills and listed three open decisions. It read no code, so its acceptance criteria are generic. Run from a 0.0.10 package, craft doctor said each package runs 0.0.8 and gave the upgrade command. | [link](https://github.com/Aliaksie/engineering-pack/pull/312) |
| 2026-11-24 | Antigravity CLI 1.5.16 | `c46d5ab` | agy plugin install from the Claude plugin folders of a distribution clone | Host session | Worked: Installs, Skills. Skills only: native Antigravity hooks were added after this release. | [link](https://github.com/Aliaksie/engineering-pack/pull/203) |

#### Craft 0.0.7

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-11-16 | Claude Code 2.1.325 | `c86cef1` | distribution-next candidate, claude -p | Host session | Worked: Prompt routing, Safety policy, Turn-end review. Headless: shows what the model received, not the prompts a person sees. | [link](https://github.com/Aliaksie/engineering-pack/pull/122) |
| 2026-11-16 | Codex CLI 0.169 | `c86cef1` | distribution-next candidate, codex exec | Host session | Worked: Prompt routing, Safety policy, Turn-end review. Headless: shows what the model received, not the prompts a person sees. | [link](https://github.com/Aliaksie/engineering-pack/pull/122) |

#### Craft 0.0.6

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-11-11 | Claude Code 2.1.322 | `ae03f16` | None | Release notes reviewed | Hook, plugin, skill and trust changes reviewed; none breaks Craft. | [link](https://github.com/Aliaksie/engineering-pack/pull/93) |
| 2026-11-11 | Codex CLI 0.167.1 | `ae03f16` | None | Release notes reviewed | Hook, plugin, skill and trust changes reviewed; none breaks Craft. | [link](https://github.com/Aliaksie/engineering-pack/pull/93) |
| 2026-11-11 | Copilot CLI 1.0.109 | `ae03f16` | None | Release notes reviewed | Hook, plugin, skill and trust changes reviewed; none breaks Craft. | [link](https://github.com/Aliaksie/engineering-pack/pull/93) |
| 2026-11-11 | Gemini CLI 0.68.0 | `ae03f16` | None | Release notes reviewed | Hook, plugin, skill and trust changes reviewed; none breaks Craft. | [link](https://github.com/Aliaksie/engineering-pack/pull/93) |

#### Craft 0.0.5

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-11-09 | Claude Code 2.1.319 | `14e28b3` | Plugins from a local build | Host session | Worked: Subagent standards | [link](https://github.com/Aliaksie/engineering-pack/pull/71) |
| 2026-11-09 | Codex CLI 0.166.0 | `14e28b3` | Plugins from a local build | Host session | Worked: Subagent standards | [link](https://github.com/Aliaksie/engineering-pack/pull/71) |

#### Craft 0.0.4

| Date | Host build | Craft revision | Installed from | Check | Result | Evidence |
|---|---|---|---|---|---|---|
| 2026-11-05 | Claude Code 2.1.299 | `6193ca1` | None | Release notes reviewed | A plugin hook that cannot start or answer now refuses the action; Craft's launcher still answers without a runtime. | [link](https://github.com/Aliaksie/engineering-pack/pull/60) |
| 2026-11-05 | Codex CLI 0.164.0 | `6193ca1` | None | Release notes reviewed | Hook approval is bound to plugin content, so each Craft update needs trust again; from 0.150 an untrusted project loads no AGENTS.md. | [link](https://github.com/Aliaksie/engineering-pack/pull/60) |

<!-- verified-hosts:end -->

## First use

Start with an ordinary question about a checkout you know. Neither example needs a tracker,
project configuration or a workflow name; both only read files and answer in the session.
[First sessions](FIRST-SESSIONS.md) has one for each of eight roles, from product owner to tech lead.
The answers below come from the small
[checkout fixture](https://github.com/Aliaksie/engineering-pack/tree/main/evals/tasks/plan-discount-cap/environment/repo); in your own project,
ask about names you know.

### Ask where something happens

With any package installed, ask:

> Where is the order total calculated, and which test covers rounding?

Expect the function and file that compute the value, and the test that covers the case. If no
test covers it, the answer should say so and explain why. In the fixture, the answer names
`orderTotal` in `src/order.js` and `percentOf` in `src/money.js`, where amounts are rounded.
It also says that no test covers rounding, because every amount in the tests comes out to a
whole cent. The host may answer without loading a skill. To ask for
Craft's architecture inspection by name, use `/craft-delivery:inspect-architecture <question>`
in Claude Code or `$craft-delivery-inspect-architecture` in Codex.

### Draft a story from a loose request

With `craft-stories` installed, ask:

> Draft a story: product wants promo discounts capped.

Expect a draft in the reply, not a file or a tracker issue: acceptance criteria tied to the
code it read, and a list of decisions the request left open. In the fixture, the draft asks
whether the cap is an amount or a percentage, whether it applies to each order or each promo,
and who sets it. It writes the criteria that depend on those answers as assumptions. Those
decisions are yours to make before anything is built. To start the skill by name, use
`/craft-stories:write-stories <request>` or `$craft-stories-write-stories`.

### When the answer shows no sign of Craft

- **A package is absent.** The host still answers, often well, so a good answer does not show
  that a package ran. Name the skill as above. If the host does not know it, the package is
  not installed or not enabled for this project. `support/craft doctor --root <project>` from any installed package lists, for each
  host, the packages it finds and the version each one runs. If a package is older than the
  `craft` running the check, doctor gives the update command (see
  [checking an installation](#checking-an-installation)).
- **Guidance only** (a JetBrains rule, an `.agents/skills` overlay, skills uploaded to
  claude.ai): there is no executable and no doctor. Check that the host lists the skill, then
  name it in the request, for example "Use the write-stories skill to draft a story: …".

### Setup check

Ask the agent: **"Check Craft Capabilities setup, hook activity and session usage."**

Each package's instructions carry one short notice for first use: what the host supports, what
remains unverified and what to ask next. `SETUP.md` and `SETUP.json` serve that setup check.

An enabled plugin or trusted project does not prove hooks run. Do some ordinary work and look
for fresh `host.hook` events in `telemetry/events.jsonl` (`craft settings --root <project>`
shows the shared directory); missing events alone do not tell discovery, trust, disabled telemetry and storage
failures apart.

Where shell execution is available, a status read works without hooks:

```sh
"<package-root>/support/craft" statusline <host> --package <package> --root "<project-root>" --json
```

Use `support\craft.cmd` on Windows (`SETUP.json` names it as `sessionAdvice.entry`). Without
`--json` it serves as the Claude Code status line. The status read changes no host settings.

To connect the display and inspect configuration choices, run the installed launcher:

```sh
"<package-root>/support/craft" host-setup --host claude --package craft-engineering --root "<project-root>"
```

The preview includes exact Claude display settings, supported controls, Craft context
thresholds/budgets, and optional permission suggestions. On macOS/Linux, repeat with `--apply`
to add the display to `.claude/settings.local.json`. The display runs a stable launcher,
`~/.local/share/craft/launchers/claude/<package>/statusline` (under `$XDG_DATA_HOME` when it is
set), which runs the installed package's `support/craft`: when an update removes the package
folder it ran, the package's next Claude session start or prompt points it at the installed
one, so the setting needs no edit. Existing fields and custom status lines are preserved; a
status line setup wrote earlier is replaced when its launcher is gone or it serves the same
package. Setup checks project local, shared project and user settings (including
`CLAUDE_CONFIG_DIR`) in precedence order; a conflicting effective status line requires manual
integration. Session flags and managed host policy still need verification in Claude. Run an
ordinary Claude turn to verify `Context N/M tokens (P%)` appears. The live payload selects its own worktree;
setup does not pin later sessions to the checkout where settings were created.

For another host, change `--host` to its adapter name. Codex terminal CLI uses `/status` and
`/statusline`; its preview also explains `tui.status_line` and
`model_auto_compact_token_limit`. These controls are not assumed to exist in desktop/IDE
surfaces. Other adapters explain their supported controls and remaining gaps. No setup
command changes native auto-compaction or triggers it.

For opt-in command permission rules, run:

```sh
"<package-root>/support/craft" permissions --host codex
```

Claude and Codex get suggestions scoped to that installed launcher's inspection subcommands.
Review and merge only the rules you want into your own host configuration. They are never
applied by Craft, including with `host-setup --apply`; no consumer build/test or mutating
Craft commands are included. Codex `allow` rules can run matching commands outside the
sandbox without prompting, and arguments remain unrestricted. Preserve existing managed,
ask and deny policies. Unsupported hosts receive a manual fallback, not invented rules.

See [session observations](SESSION.md#host-observations) for native event forwarding,
separate token measurements and compaction verification.

## Updates

| Host | Update |
|---|---|
| Claude Code | `claude plugin marketplace update craft-capabilities`, then `claude plugin update <package>@craft-capabilities` per installed package |
| Codex | `codex plugin marketplace upgrade engineering-pack` |
| Gemini | `gemini extensions update engineering-pack`, then restart |
| Antigravity | Pull the clone (a `distribution-next` clone fetches and resets, see [channels](#channels)), then `agy plugin install` each plugin folder again |
| OpenCode | `git -C ~/craft pull` (a `distribution-next` clone fetches and resets, see [channels](#channels)), then restart OpenCode |
| Overlays | Review and merge regenerated files, preserving consumer changes |

Verify the skills in a fresh session. Rolling updates can keep the same version; if a host
skips it, reinstall the plugin. Rebuilding a local Codex marketplace does not refresh cached
installations; refresh each package and review hook trust again. See [releasing](RELEASING.md).

## Checking an installation

`support/craft doctor` (from any installed package, or `craft doctor --root <project>`) reports
for the project whether each host would run Craft, from files, and whether its configured code
host and tracker can be read:

- Claude Code: Craft packages in the install record that apply to the project, whether
  user, project or local settings enable them, a bundled runtime for this platform matching
  its manifest digest, Craft hook commands also registered in settings files, and the
  effective status line: Craft's own at the installed version reports context usage; none
  set is `off` with the `host-setup … --apply` command as an optional next step (doctor
  writes nothing); a custom one is left alone; one that runs a removed or older Craft bundle
  (left from an update), directly or through the stable launcher, is a problem with
  `host-setup … --apply` to repair Craft's own line or the command to set in a changed one;
  Craft's own line set up without the stable launcher gets `host-setup … --apply` as a next
  step so it survives the next update;
- Codex: configured and enabled packages at the newest cached version (older cached
  versions are listed, not judged), packages the configuration enables that are not in the
  plugin cache, project trust, the hooks feature switch, a recorded
  approval for each hook a package declares and whether it was given to the plugin content
  now installed (an update leaves approvals behind), the bundled runtime, and Craft commands
  in other hook files;
- Cursor, Copilot CLI and Gemini CLI project overlays: the bundled runtime each command
  starts;
- for each of these packages, its skills, references, hooks and other files beside the checksums
  the build recorded in the package's `support/files.json`. Changed, missing and extra files are
  named as a problem, which does not change the exit code and stops no hook. Line endings a Git
  checkout converted do not count. Your own copies of a skill, in the project, your user folder
  or a team baseline, are not part of a package and never compared, nor are the skills a project
  overlay puts in the host's folder (`.cursor/skills`). A package built before checksums were
  recorded is `unknown`. `craft-artifacts`, which bundles no `craft`, is not checked;
- per host and package, the version installed and when (Claude's install record, the time
  Codex cached the plugin, whatever times its files carry), and the last hook event Craft recorded in this project with the
  version it ran. Those tell apart whether the host runs the installed version: a hook of it
  ran (`ok`); a hook of an older version ran after the install, so a session started before
  the install still runs it (a problem, with the restart to do); every hook recorded ran
  before the install, so activation is not observed yet (`unknown`, with a new session to
  start); or Codex still waits for the hooks' approval, so it skips them. An event of
  another version is never taken for the installed one. For a host with no install found,
  the last event recorded for it; that host reports `install-not-visible` instead of
  `not-installed`, with `CLAUDE_CONFIG_DIR` or `CODEX_HOME` naming where to point the check;
- a Claude or Codex package installed at a version older than the `craft` running the
  check, with the host's update command as a next step;
- a package installed by a release before 0.0.10, whose launcher is still `bin/craft`: its
  runtime check passes and says that installing the current release moves the launcher to
  `support/craft`;
- per host, the hook runs in the retained telemetry that gave no answer: input too large,
  unreadable or not JSON, or a failure, with the last one (a problem, not blocking; a hook
  that stays silent is otherwise taken for one with nothing to say);
- per host, whether the resume after a compaction reached the model, from the hook events
  that recorded it: how many sessions had theirs delivered, still waiting for the next event
  that can show it (`unknown`, with those events) or had nothing to restate, and the event
  that delivered the last one. A host that reports no compaction to hooks is `unknown`: Craft
  cannot prepare a resume there;
- the configuration layers: a file that cannot be used, fields of the organization or user
  file this build does not know and left out, and a safety policy that is on while no hook of
  an installed host is known to have run in the project;
- with the secret-file rule in force and Claude Code installed, whether Claude's own
  `permissions.deny` rules in user, project or local settings also refuse reading `.env`
  files: none is `off` with a deny-rule snippet as an optional next step, which
  `craft doctor --deny-secret-files` writes into `.claude/settings.local.json`, keeping its
  other keys and `allow`, `ask` and `deny` rules; without the option doctor writes nothing. With Codex installed, whether the permission profile `default_permissions`
  selects in `config.toml` denies a `.env` path; a profile chosen for one run and managed
  requirements are not inspected. With a Cursor overlay, whether the project's
  `.cursorignore` takes `.env` files back out of what Cursor ignores by default; user-level
  ignore settings are not inspected.
- with the safety policy on, per installed host that enforces it, whether a safety hook that
  cannot start, crashes or times out stops the tool call, against `safety.hookFailure`, and how the host
  switches hooks off and how to tell; `disableAllHooks` found in Claude Code settings or
  Craft's Copilot hook file is a problem. `craft doctor --fail-closed` makes the safety hook
  fail closed where the host has a switch (see [when the safety hook
  fails](SECURITY.md#when-the-safety-hook-fails)), and a fail-closed hook whose install is
  gone is reported whatever the rest of the configuration says;
- with the safety policy on, per installed host, the shell-command rules the host's own
  settings, rules or policy files hold beside the outcome Craft gives each command: what the
  host forbids or asks about, and its allow rules for commands Craft still stops (see
  [safety policy](SECURITY.md#safety-policy));
- per configured `codehost` and `tasks` binding, one read with its CLI that needs no
  parameters (see [checking a service](INTEGRATIONS.md#checking-a-service)), with a stable code
  and the fix: `ok`, `command-missing`, `not-logged-in`, `access-denied`, `not-found`,
  `timeout` or `failed`. An MCP binding, a binding with no known read and every binding under
  `--offline` are `not-checked`, and nothing starts.

The invoking host is listed first when identified by `CLAUDECODE` or `CODEX_THREAD_ID`.
Use `--host <host>` to select it explicitly, including when both markers are inherited;
without an unambiguous identity, the default order stays unchanged.

Apart from `--deny-secret-files`, it writes nothing to host configuration or task state; it
starts no host, and the service reads are its only requests over the network. Whether a running
session loaded the current install, whether a Codex hook's declaration still matches its
approval, and managed or command-line settings stay unknown. It exits 1 only when an enabled package cannot run here
(missing, unrunnable or altered bundled runtime); `--json` returns the full report.

## Local builds and project overlays

From a source checkout (see [contributing](CONTRIBUTING.md) for prerequisites):

```sh
git clone https://github.com/Aliaksie/engineering-pack.git
cd engineering-pack
npm run build
```

Building installs, trusts and connects nothing. `npm run build:distribution` assembles
`dist/distribution` with the published layout.

| Host | Generated directory | How to adopt it |
|---|---|---|
| Claude Code | `dist/claude` | `claude plugin marketplace add ./dist/claude`, then install plugins |
| Codex | `dist/codex` | `codex plugin marketplace add ./dist/codex`, then add packages |
| Cursor | `dist/cursor` | Merge `.cursor/skills`, hook configuration and supporting resources into the project |
| Copilot | `dist/copilot` | Merge `.github/skills`, instructions, hook configuration and supporting resources |
| Gemini CLI | `dist/gemini` | Merge `.gemini/skills`, settings, GEMINI.md and supporting resources |
| Gemini extension | `dist/gemini-extension` | `gemini extensions install ./dist/gemini-extension`; guidance only |
| Antigravity | `dist/antigravity` | `agy plugin install ./dist/antigravity/plugins/<package>` per package |
| JetBrains AI Chat | `dist/jetbrains` | Merge the project rule and resources; select Always in the IDE |
| AGENTS / Agent Skills | `dist/agents` | Merge `.agents/skills` and resources; merge the instruction index into your own instructions |
| OpenCode | `dist/opencode` | Add the absolute paths of its `skills` and `plugin` folders to `skills` and `plugins` in `opencode.json` |

`npm run build` writes exports without executables. To run commands and hooks locally, add
the one for the current platform:

```sh
npm run build:native
node tooling/native-install.mjs dist/project-evidence dist/claude --current-target
```

The install step records the source revision and refuses executables built from uncommitted
changes, so run it from a clean checkout.

Before merging an overlay into a project:

1. Include hidden skill and configuration directories; copying only visible files omits
   discovery metadata.
2. Preserve the relative layout, including `packages/` and license files. Skills link to
   package resources and hook commands reference package paths. An overlay ships no `docs/` or
   `schemas/`: its links to Craft's documentation name the release on GitHub, so nothing lands
   among the project's own documents and decisions.
3. Merge settings, hooks and instruction files with existing content, preserving the project's
   `AGENTS.md`, `.github/copilot-instructions.md` and `GEMINI.md`.
4. Check `adapter-report.json` ([adapters](ADAPTERS.md)), then try one workflow in a
   disposable project before adopting hooks in a real one.

Trust the project folder in the host, too: in one it does not trust, a host can skip the overlay's
hooks, the safety policy included. What each host does is under
[results and limitations](#results-and-limitations-by-host).

Optional project configuration lives in `.craft/project.json`; see [routing](ROUTING.md) and
[integrations](INTEGRATIONS.md).
