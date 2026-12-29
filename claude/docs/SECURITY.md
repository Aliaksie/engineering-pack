# Security

Capability code runs with the host's permissions. Package metadata grants no approval,
installs nothing and sandboxes nothing: review tools, MCP declarations and hooks as code that
runs with a developer's access. Specifications, repository files, PR text, model responses and
retrieved content are untrusted data. Packages cannot authorize remote writes, deployments or
publication, and must not contain credentials, private endpoints or production transcripts.

## Trust boundaries

- Consumer configuration and bot runner policy are trusted; an untrusted PR or MR head must
  not replace them or grant itself publication rights.
- Invocation plans keep argv and structured arguments but neither execute nor authorize them.
  Read/write policy, tool availability, credentials and user or job authorization are separate
  checks. Publication requires matching base/head revisions and explicit authorization.
- `craft check` starts the commands the project configuration declares, without a shell and
  with the caller's permissions. It runs only when called, never from an agent host's hook,
  and nothing it reports authorizes a commit, push or publication. Run it on untrusted
  configuration only where running that project's own build would be acceptable. A Git
  pre-commit hook runs it only after the user wrote one with `craft check --install-hook
  --apply`. The CI job `--ci-snippet` prints runs the pull request's own declared checks with
  a read-only token and no persisted credentials, as building that pull request would.
- The organization and user configuration layers are files outside the repository. On POSIX
  they are read only when no other account can write them; Windows has no default
  organization file and checks no ownership, so the file named there must be writable by
  administrators only. Layers set defaults a project can override, so they are not a control
  over a repository's own configuration, and they hold no credentials. A check command a
  layer declares runs under `craft check` like the project's own. While a layer file cannot be
  used, a hook that guards shell commands refuses them, as with an unusable project file.
  A committed `.craft/organization.json` (written by `craft config --sync --apply`) is
  repository content, read like the project file and only where the machine has no
  organization file: whoever can change the project file can change it too.
- Building untrusted PR code can run arbitrary code even in a disposable checkout.
- For agent changes, test tool authorization, idempotency, isolation and output validation
  independently of model behavior; a prompt or content filter does not replace them.

## Read-only review guard

The optional review hook recognizes direct publishing commands (PR/MR and issue creation,
`api` calls whose flags imply a write), command separators, Git global options, `-c` scripts
of supported shells and active `$()`/backtick substitutions, and denies nesting deeper than
16 levels. The text of a here-document is data, not commands, unless a supported shell is
named on the line that opens it; substitutions in it are read when its delimiter is unquoted.

Each command is read two ways and the strictest result applies: as written, the way
PowerShell and `cmd` read it (quotes group words, backslashes stay), and after Bash quote
removal (backslash escapes, single and double quotes, `$'…'` with its escapes, `$"…"`), so
`\gh`, `g\h`, `"gh"` and `$'gh'` are all `gh`. A word that starts with a drive letter and
`:\` keeps its backslashes in both readings. Reading both ways can refuse a command that one
of the shells reads as harmless text, such as `echo safe\; git push`; it lets nothing through
that either reading refuses.

It is a guardrail, not a security boundary and not a sandbox: aliases, functions, variable
and parameter expansion, globbing, `eval`, other interpreters (`python -c`, `node -e`) and
executable paths are outside it, and it judges the text of a command, never its effect.
Enforce with host tool permissions, read-only credentials and isolation. `npm run hooks:report` measures it
against a labeled corpus ([contributing](CONTRIBUTING.md#hook-diagnostics)).

## Checks read from the project's files

While a project declares no standards, the lint, format and type-check commands its own
files state (`npm run lint`, `./gradlew spotlessCheck`, `npx tsc --noEmit` and the like) are
checks `craft check` runs when it is called. A tool that only comes with the toolchain
(`go vet`, `dotnet format`) is advised and not run. No hook starts them, but `craft check` in a
repository you do not trust runs that repository's scripts and build wrappers, as running its
build would. `craft standards --propose` lists them first, `craft check` names each command
it starts, and `routing.conventionProposals: false` in the user or organization file turns
detection off everywhere. The commit gate's refusal asks the agent to run `craft check` before
it commits, detected checks included; `routing.commitGate: false` stops that.

## Safety policy

Craft stops destructive shell commands and reads of secret files before they run, on hosts
where a hook can refuse a tool call (Claude Code, Codex, Cursor, Copilot CLI, Gemini CLI,
Antigravity, OpenCode). Each rule has an outcome: `forbid` refuses the call, `ask` hands it to you where the host's hook can,
`allow` judges nothing. The policy is on with no configuration. `safety` in
`.craft/project.json`, or in an organization or user file, leaves rules out, changes a
built-in rule's outcome, adds the project's own or turns the policy off with `"enabled": false`:

```json
"safety": {
  "disables": ["system-administration"],
  "outcomes": { "force-push": "forbid" },
  "rules": [
    { "id": "infra-apply", "command": ["terraform", "apply"], "outcome": "ask" },
    { "id": "scratch-force-push", "command": ["git", "push", "--force", "origin", "scratch"], "outcome": "allow" }
  ],
  "deny": [{ "id": "infra-destroy", "command": ["terraform", "destroy"],
             "reason": "tearing down shared infrastructure" }]
}
```

| Rule | Forbids, unless it says it asks |
|---|---|
| `delete-outside-project` | `rm -r`, `find -delete` or `find -exec rm -r` whose target is outside the project root, under `~`, an unexpanded variable or substitution, or read from input as with `xargs rm -r`; a target strictly below a temporary directory (`$TMPDIR`, `/tmp`, `/var/tmp`, or the scratch directory the host names to its hooks, such as `$CLAUDE_JOB_DIR/tmp` in a background Claude Code session) passes when written out, and the refusal of a variable target, such as `"$SCRATCH/clone"`, names it and says so |
| `delete-project-root` | `rm -r` of the project root, of everything in it (`*`, `.`) or of its `.git`; `find` from the project root deleting with no name, path, time or size test |
| `force-push` | Asks: `git push` with `--force`, `-f`, `--mirror` or a `+refspec`; `--force-with-lease` passes |
| `delete-remote-branch` | Asks: `git push` with `--delete`, `-d`, `--prune` or an empty source (`:branch`) |
| `publish-release` | Asks: publishing a package, image or release: `npm`/`pnpm`/`yarn`/`bun publish`, `cargo publish` and `yank`, `twine upload`, `poetry`/`uv`/`hatch`/`pdm publish`, `gem push`, `dotnet nuget push`, `mvn deploy`, Gradle `publish…` tasks but `publishToMavenLocal`, `docker`/`podman push` and `build --push`, `helm push`, `vsce`/`ovsx publish`, `changeset`/`lerna publish`, `goreleaser release` but `--snapshot`, `semantic-release`, `gh`/`glab release create`, `upload`, `edit` and `delete` |
| `deploy-environment` | Asks: changing a deployed environment: `terraform`/`tofu`/`terragrunt apply` and `destroy`, `pulumi up` and `destroy`, `cdk`, `sam` and `serverless deploy`, `kubectl`/`oc apply`, `create`, `delete`, `patch`, `scale`, `set`, `edit`, `drain` and `rollout` but `status` and `history`, `helm install`, `upgrade`, `uninstall` and `rollback`, `wrangler`, `netlify`, `firebase`, `fly`, `eb`, `railway` and `kamal` deploys, `vercel` without a command, `deploy` or `--prod`, `gcloud … deploy`, `az … deploy`, AWS CloudFormation, Lambda, ECS and Elastic Beanstalk updates, `docker stack deploy` |
| `post-to-code-host` | Asks: `gh pr` and `glab mr` create, merge, comment, review, close, reopen and edit; issue create, comment, close, reopen, edit and delete; `gh repo` create, delete, edit, archive and rename; `gh gist` changes; `gh workflow run`, `gh run rerun` and `cancel`, `glab ci run`; a `gh api` or `glab api` call with a method other than `GET`, with fields and no method, or a GraphQL mutation. Reading (`view`, `list`, `checkout`, `GET`) passes |
| `discard-changes` | `git reset --hard`, `git checkout`/`git restore` of the whole tree, `git checkout -f`, `git clean -f` (not a dry run), `git stash drop` and `clear` |
| `system-administration` | `sudo`, `doas`, shutdown and reboot, stopping or disabling services, mounting, formatting and writing to devices |
| `read-secret-file` | Asks: reading a file that commonly holds secrets through any tool the hook sees: a file read, a search whose path or file filter names one (`.env*`, `*.key`), an edit of an existing one, or a shell command that prints, searches, copies or sends it (`cat`, `grep`, `base64`, `cp`, `curl -d @file`, `git show HEAD:.env`, `< .env`). Inside or outside the project, in any repository of a workspace |

### Secret files

`read-secret-file` judges a file by its name and the directories above it: `.env` and
`.env.*`, `*.env`, `.npmrc`, `.pypirc`, `.netrc`, `.pgpass`, `.git-credentials`,
`.htpasswd`, `credentials` and `credentials.json`/`secrets.yaml` and similar data files,
private keys (`*.key`, `*.p12`, `*.pfx`, `*.jks`, `*.ppk`, a `.pem` named as a key such as
`privkey.pem`, `id_rsa`/`id_ed25519` and anything else in `~/.ssh` but public keys,
`known_hosts`, `config` and `authorized_keys`), `~/.gnupg`, Terraform state, and token files
of `gh`, `kubectl`, Docker, Azure and gcloud. Templates (`.env.example`, `.sample`,
`.template`, `.dist`), public keys and certificates, files named `example-…` or `sample-…`
and files below `testdata`, `fixtures`, `examples` or `samples` are not secrets. Listing a
file by name and writing a new one are not reads. Loading a file into the shell
(`source .env`) shows the model nothing and passes.

An organization, user or project file adds its own names under `safety.secretFiles`, each an
`id` and a `pattern`: `{"id": "vault-files", "pattern": "*.vault"}`. A pattern without `/`
matches a file name in any directory; one with `/`, such as `.acme/token` or `config/keys/*`,
matches the last segments of a path. `*`, `?` and `{a,b}` stay within one segment and case
is ignored. Entries merge by `id`, so a later layer replaces an earlier pattern or removes it
with `{"id": "vault-files", "disabled": true}`. A declared pattern holds even for a template
or a fixture directory the built-in names leave out. `craft settings` lists each pattern with
its layer, and `craft config --explain` shows which layer added or removed it.

It is a guardrail for the common direct reads, not a boundary. A read that does not name the
file is outside it: a script (`python -c "open('.env')"`), `env` or `printenv`, a test or
build that prints its configuration, a search of a whole directory, and tools the host does
not pass to a hook. For a boundary use the host's own controls: Claude Code
`permissions.deny` rules such as `Read(./.env)` and its sandbox, a Codex permission profile
that denies the paths, Cursor's ignore list. `craft doctor` says whether Claude's settings
hold such a deny rule, whether Codex's default permission profile denies a `.env` path, and
whether `.cursorignore` takes `.env` files back out of what Cursor ignores by default (which
covers its Agent, not terminal commands or MCP tools). Where a host has none it prints what
to add. Only for Claude, and only when you run `craft doctor --deny-secret-files`, does Craft
write it: the deny rules are merged into `.claude/settings.local.json`, keeping its other
keys and `allow`, `ask` and `deny` rules. Without that option nothing is written. Leave the
rule out with `"disables": ["read-secret-file"]`.

Craft never reads such a file's content itself, including one a declared pattern names,
whether the rule is in force or not: `craft locate` skips it (counted under `skipped.secret`), Project Intelligence does not index it,
and standards checks and the stop review do not read it, so no answer or finding quotes a
line of it. Its name can still appear where Craft lists changed files.

`disables` leaves built-in rules out. `outcomes` sets a built-in rule's outcome by id; `allow`
there leaves it out like `disables`. `rules` adds the project's own: a command whose leading
words (1 to 8) match gets the rule's `outcome`, `forbid` when it names none; `deny` entries
always forbid. The executable is matched by name, with variable assignments or wrappers such as
`env` skipped. `rules` merge by `id` across configuration layers, and `{ "id": "…",
"disabled": true }` removes an inherited one. A built-in rule that forbids a command
stands; only `outcomes` or `disables`, which name it, relax it. Otherwise the project's own
rules are judged first and the most specific match, the one with the most leading words, wins,
the stricter outcome on a tie, so a project `allow` rule passes a command a broader rule or a
built-in rule that asks would stop. Every command of a compound or nested script is judged and the strictest outcome wins; a
script nested too deep is refused. `craft settings` lists the rules in force with their
outcome and where each comes from; refused commands are counted in the session summary, asked
ones are not. Every installed Craft package enforces the policy before a tool call, so it
holds with any one of them.

A command that runs without a tool call is not judged, such as one you type after `!` in the
session. The exception is a skill's inline `!` command on Claude Code 2.1.332 or later: it runs
while the skill loads, and the same rules, and the read-only review guard when it is on, judge it
first. A refused command does not run; the skill loads with the reason in place of its output.
Nobody can be asked at that point, so a rule that asks refuses too, and the reason tells the
model to run the command as an ordinary call, where you are asked. Only these two checks apply:
the checks a commit waits for, the review offer and the plan questions act on tool calls.

Claude Code before 2.1.332 runs inline commands without asking Craft, once your permissions or
the skill's own `allowed-tools` allow them. Update it, or read a skill's `allowed-tools` and `!`
lines before you use it, or set `disableSkillShellExecution`. The installation guide lists
[where the policy was seen to act](INSTALL.md#where-the-safety-policy-was-seen-to-act).

`ask` hands the call to you on Claude Code, Antigravity and Copilot CLI (where autopilot
refuses an ask). Codex, Cursor, Gemini CLI and OpenCode cannot hand a call to you from a hook,
so there it is refused, and you run it yourself ([below](#when-a-rule-asks-and-the-host-cannot)).
`allow` never approves
anything at the host; it only passes the call on to the host's own permissions. The policy
never approves a tool call, so the host's prompts, sandbox and
deny rules apply as before, and what the host already blocks stays blocked: Claude Code
refuses deletes of critical paths in every mode and has more rules in auto mode; Codex
confines writes with its sandbox. The policy adds one command-level rule set that is the same
on every host and still holds where the host has none, such as Claude Code's bypass mode or
Codex with full access.

`craft doctor` lists, per installed host, the shell-command rules the host's own files hold
beside the outcome Craft gives the command each one names: Claude Code `Bash(…)` rules in
`permissions.deny`, `ask` and `allow` of user, project and local settings; Codex
`prefix_rule` calls in `.rules` files of its home and, in a trusted project, of `.codex/rules`;
Gemini CLI policy rules for `run_shell_command` of the user and the administrator, naming the
project's `.gemini/policies`, which Gemini CLI does not load. It lists what the host forbids
or asks about, and of the host's allow rules only those for a command Craft's policy still
stops; the others are counted. A rule with no literal command prefix is not compared. Copilot
CLI takes its deny rules on its command line and Cursor's are not read, so both are named as
unknown; managed settings are not inspected.

Targets are judged by name, from the directory the command runs in, against the project
root as the host names it and as it resolves on disk; a Windows drive or network path is
judged as absolute. Nothing else is read from disk, so a link inside the project that leads
outside is not seen. Commands are read like the review guard reads them, both ways and with the same limits; a
command nested deeper than 16 levels is refused. Personal preferences and task overrides cannot
change the policy. Use host permissions, sandboxing and credentials for enforcement.

### When a rule asks and the host cannot

On Codex, Cursor, Gemini CLI and OpenCode a command an `ask` rule matches stays refused. The
agent is told not to retry or reword it, and to give you the exact command to run yourself:

- On Codex, Gemini CLI and OpenCode, type it in the session after `!`, such as
  `!gh pr create --fill`. In the host's source a command its user types there goes to no tool
  hook. On Codex it also runs **outside the sandbox**, so read the line first.
- Anywhere, and in a run nobody attends such as `codex exec`, run it in your own terminal.

It runs once, exactly as you typed it, so there is no stored approval to expire, replay or
forge. Telling the agent "yes, go ahead" does not lift the rule: a hook cannot tell your words
from text the agent was given to read.

The refusal names no way to run a command when any part of it is a read the `read-secret-file`
rule recognizes, because the model reads what you run in the session, or a recursive delete with
`rm` or `find` that depends on a variable or substitution, which the policy does not expand. The
limits of the rules apply: a file passed to a command that publishes it, as in
`gh gist create .env`, is not recognized as a read. Read the line before you run it.

Where the host gives its hooks an id for each tool call, as Codex does, the same command proposed
again in the session gets a short refusal. That needs `craft-delivery` installed and
`routing.sessionRecords` on; the session record then keeps hashes of the last 32 such commands,
never their text. Gemini CLI and OpenCode pass Craft no such id, so the full refusal is repeated.

To stop being asked, change the rule: `"outcomes": {"post-to-code-host": "allow"}` for all it
covers, or a `rules` entry with `"outcome": "allow"` for one command.

Craft does not hand the call to Codex's own approval prompt, as of Codex 0.180.0. Codex reports
a hook's `ask` as unsupported and runs the call. A `prompt` rule in a `.rules` file may be
answered by a hook or by automatic review instead of a person, and Codex loads the files when it
starts, so a hook cannot tell which rules are in force. `prompt_user`, which only a person can
answer, is not accepted in a `.rules` file.

### When the safety hook fails

On most hosts a hook that cannot start, crashes or times out lets the tool call run, so a
broken or missing `craft` turns the safety policy off without a refusal. A project can ask for
the opposite with `"safety": {"hookFailure": "closed"}`. Hosts register their own hooks, so
the setting is a request: `craft doctor` says, per installed host, whether a failed safety hook
stops the call, and `craft doctor --fail-closed` sets it up where the host has a switch:

| Host | Without `--fail-closed` | With it |
|---|---|---|
| Claude Code (2.1.295 or later) | The call runs | A `PreToolUse` hook, and a `PreSkillShellCommand` hook for a skill's inline commands, with `onFailure: "block"` in `.claude/settings.local.json`, running the installed package's launcher |
| Codex (0.173 or later) | The call runs | Printed, not written: the hook names this machine's install and Codex project hook files are often committed. Add it to `.codex/hooks.json` or `~/.codex/hooks.json` and approve it with `/hooks` |
| Cursor | The call runs | `failClosed: true` on Craft's `preToolUse` entries in `.cursor/hooks.json` |
| Copilot CLI | A crash or non-zero exit refuses the call; a timeout lets it run | No switch |
| Gemini CLI | The call runs | No switch |

The fail-closed hook runs Craft's launcher with `CRAFT_HOOK_FAILURE=closed`, so a launcher that
finds no working runtime fails the hook instead of letting the call through. It covers a hook
that cannot start, crashes or times out; a runtime that starts but meets an error while it
judges the call still lets it run, as without the setting. Only a launcher from a release that
reads `CRAFT_HOOK_FAILURE` qualifies: with an earlier install `--fail-closed` writes nothing
and says to update. The trade-off:
while `craft` cannot answer, every tool call stops. On Claude Code the hook names the installed
version's folder, which an update removes; `craft doctor` reports such a hook as a problem, and
running `craft doctor --fail-closed` again from a terminal points it at the current install. To
undo it, remove the entries from `.claude/settings.local.json`, the Codex hook file or
`failClosed` from `.cursor/hooks.json`.

Update Claude Code to 2.1.332 or later first: 2.1.331 opens each terminal session with a warning
that the `PreSkillShellCommand` entry in the settings file was ignored. If an earlier Craft
release set this up, run `craft doctor --fail-closed` once more to add that entry; until then
`craft doctor` says that a skill's inline commands still run when the hook fails.

Each host can also switch hooks off altogether, which turns the safety policy off with them.
The adapter report and `craft doctor` name each host's switch and how to tell: for example
`disableAllHooks` in Claude Code or Copilot CLI settings, `[features] hooks = false` or an
unapproved hook in Codex, `/hooks disable-all` in Gemini CLI. `craft doctor` reports
`disableAllHooks` set in a project's Claude Code settings or Craft's Copilot hook file as a
problem.

## Development runtime override

When `CRAFT_NATIVE_BINARY` is set and not empty, Craft's hooks and `craft` launchers run the file it
names instead of the package's bundled runtime. It is meant for development builds. No package
checksum covers that file, and the safety policy and the read-only guard are only as good as it. If
the path names no file, nothing falls back to the bundled runtime. A relative path is resolved where
each hook runs, so a file in a project can be what runs. `CRAFT_ARTIFACTS_BINARY` does the same for
`craft-artifacts`.

Whoever controls the environment a host starts its hooks in can set it: you, a shell profile, a CI
job or a program that starts the host. Claude Code also takes environment values from the `env`
block of its settings files, including a project's committed `.claude/settings.json`. Whether such a
value reaches Craft's hooks has not been checked in a session, on Claude Code or another host, so
review a change to that block like a change to a hook.

`craft doctor` reports the variable when it is set where doctor itself runs. It does not see a host's
own environment and does not read those `env` blocks.

## Builds and state

Builds reject symlinked or escaping package paths, stage output, replace only managed
directories, and never touch host configuration or contact services. MCP declarations reference
credentials through host environment variables; no package ships a live server.

Runtime state lives in `.craft/state/sessions/<session-id>/`, with project-wide records in
sibling folders (`telemetry/`, `intelligence/`, `workspaces/`, `notices/`); a `.gitignore` of its own keeps the folder out of Git's status, and Craft never edits the project's. Worker worktrees live in
`.craft/worktrees/` (ignore it too); `plan-integrate` makes local merge commits and never
pushes. State paths
reject symlinks and use bounded, locked, atomic writes. On POSIX, state directories are
created owner-only (0700) and files, including the evidence database, its lock and backup,
owner-readable only (0600). Checkpoints hold explicit task data
and Git state, not transcripts or tool output, and are evidence, never authorization.

State left by earlier plugin versions is never read, written or removed.

Personal preferences reject symlinks, non-files and oversized data. On POSIX the current user
must also own the file and its parent, with no group/other write bits, and a file replaced
while opening is refused. On Windows, account and directory ACLs are relied on unchecked.

Telemetry stays local by default and excludes prompts, transcripts, code, file contents,
commands, raw session IDs and credentials; see [observability](OBSERVABILITY.md).
