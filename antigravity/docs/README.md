# Documentation

New here? Start with [installation](INSTALL.md), then the [first session](FIRST-SESSIONS.md) for your role. To declare your
project's own standards, read [project standards](ROUTING.md#project-standards). To configure a
project, read [project configuration](PROJECT-CONFIG.md), [routing](ROUTING.md) and
[integrations](INTEGRATIONS.md). Contributors start
with [contributing](CONTRIBUTING.md) and [architecture](ARCHITECTURE.md).

## Using it

| Document | Purpose |
|---|---|
| [Installation](INSTALL.md) | Channels, per-host installation, first use, updates and local builds |
| [First sessions](FIRST-SESSIONS.md) | One short session for each of eight roles, and one rule handed through all of them |
| [Checking an installation](INSTALL.md#checking-an-installation) | `craft doctor`: whether each host would run Craft for the project |
| [Commands](COMMANDS.md) | Every `craft` command, its purpose and effects |
| [Project configuration](PROJECT-CONFIG.md) | Every `.craft/project.json` field with its type, default and meaning |
| [Project standards](ROUTING.md#project-standards) | Declaring the project's standards, their scope and level, and the checks that need no model |
| [Anchors](ROUTING.md#project-anchors) | Established standards by name, the embedded catalog and the project's own catalog |
| [Project skills](ROUTING.md#project-skills) | Routing the project's own skills, replacing or disabling package skills |
| [Test runs](ROUTING.md#test-runs) | How test commands are read, and why a run of no tests fails |
| [Routing](ROUTING.md) | Module and guidance selection, lookup, execution roles and model advice |
| [Sessions](SESSION.md) | Task lifecycle, checkpoints, state storage, reuse and session advice |
| [Acceptance contracts](ACCEPTANCE.md) | Criteria, evidence, coverage and reader views |
| [Review](REVIEW.md) | Revision-bound local review and bot integration |
| [Shipping](../plugins/craft-delivery/skills/craft-delivery-workflow-ship-change/SKILL.md) | Authorized commit, push, install, deploy, publish and license phases |
| [Integrations](INTEGRATIONS.md) | Git, codehost and tracker bindings |
| [Project evidence](PROJECT-EVIDENCE.md) | Local index of declarations and imports that lookups use by default |
| [Observability](OBSERVABILITY.md) | Local usage events, privacy, retention and OTLP opt-in |
| [Security](SECURITY.md) | Trust and execution boundaries, read-only review guard |

## Extending it

| Document | Purpose |
|---|---|
| [Architecture](ARCHITECTURE.md) | Components, interaction and constraints |
| [Rust core runtime](adr/0001-rust-core-runtime.md) | Why the runtime is one native executable |
| [Module map](adr/0002-module-map-and-boundaries.md) | Declared modules and the rules the checker enforces |
| [Dependencies and optional functionality](adr/0003-dependencies-and-optional-functionality.md) | When to integrate, contribute, extract or retain code, and keeping optional features off the hook path |
| [Executables per package](adr/0004-executables-per-package.md) | Why each package carries every platform's executable, with measured install sizes |
| [Adapters](ADAPTERS.md) | Export layouts, hook support and context injection per host |
| [Host controls](HOST-CONTROL.md) | Native worker, review and compaction phases for integrations |
| [Package format](PACKAGE-FORMAT.md) | Manifest, skills, workflows, tools, hooks and MCP |
| [Playbook catalog](PLAYBOOKS.md) | Logical identities, selection rules and shared engineering concepts |
| [Naming](NAMING.md) | Package, skill, workflow and configuration naming |
| [Evaluation](EVALUATION.md) | Package scenarios, the Harbor engineering eval, decision replay, session audits and limits on model-quality claims |
| [Findings](FINDINGS.md) | What the recorded evaluations showed, for and against Craft, and how to rerun them |
| [Contributing](CONTRIBUTING.md) | Prerequisites, local checks, CI and diagnostics |
| [Releasing](RELEASING.md) | Channels, versioned releases and stable promotion |
