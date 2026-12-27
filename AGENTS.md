# Craft Capabilities

This repository authors portable AI Capability Packages. Canonical content lives in
`packages/`; the runtime is the Rust `craft` executable (`engine`, `platform`, `application`), and the
optional `craft-artifacts` package ships its own `craft-artifacts` executable (`artifacts`, `pptx`);
host tables live in `hosts/` and export construction in `tooling/export/`. Tooling and tests
are Node ESM with no npm dependencies: Node 22+ minimum, Node 24 for development and primary
CI, Node 26 for forward checks. Rust 1.90+ builds the runtime.

## Commands

| Command | Purpose |
|---|---|
| `npm run build` | Export Claude, Codex, Cursor, Copilot, Gemini, Antigravity, OpenCode, JetBrains and AGENTS bundles into dist |
| `npm run build:native` | Build the native `craft` bundle for the current platform |
| `npm run build:distribution` | Assemble `dist/distribution` with the published branch layout |
| `npm run check:fast` | The CI fast gate locally: sources, exports, architecture, Rust format and clippy; no tests |
| `npm run check` | Validate source, craft blocks, exports, script syntax and tests |
| `npm test` | Build exports, then run Node tests |
| `npm run validate` | Validate capability manifests and referenced source files |
| `npm run validate:exports` | Check generated Claude marketplace and references |
| `npm run architecture` | Check the declared module map, dependency rules and JavaScript placement |
| `npm run validate:claude` | Official Claude validator on the built marketplace |
| `npm run sync:craft-bar` | Regenerate craft reference blocks from their canonical standard |
| `npm run docs:config` | Regenerate `docs/PROJECT-CONFIG.md` from the project schema |
| `npm run docs:hosts` | Regenerate the verified-hosts section of `docs/INSTALL.md` from `hosts/verified.json` |
| `npm run anchors:import -- <checkout> [--check]` | Regenerate the embedded anchor catalog from a Semantic Anchors checkout, or check it |
| `npm run version:sync -- <x.y.z>` | Set the pack version and its projections; `version:check` rejects drift |
| `npm run eval:report -- <result.json>` | Check recorded eval evidence; does not run or judge a model |
| `npm run eval:scenario -- run <scenario> ...` | Rerun one example scenario on a real host with Craft and without it; calls a model |
| `npm run eval:audit -- <transcript.jsonl>` | Engagement card for one real Claude Code or Codex session, or another host's scenario run |
| `npm run eval:misses -- <transcripts...> --replay` | Which recorded Claude and Codex searches the after-search hook answers, and the kinds of the rest |
| `npm run eval:probes` | Generate the unfamiliar-repository probe tasks from their manifest |
| `npm run eval:resolution` | Score Java call resolution against frozen compiler labels on a pinned repository, beside grep and `--callers` |
| `npm run example:reset -- <example> <directory>` | Put a demonstration at its pinned starting commits, or `--apply` its next step |
| `npm run eval:summary -- <harbor-job>` | Per-task, per-arm exploration and correctness of one engineering-eval run |
| `npm run overhead` | Bytes each export adds per session: skill listing, hook context, routed guidance |
| `npm run deck -- build <name>` | Build a project-owned PowerPoint deck and HTML preview |
| `npm run route -- ...` | Resolve modules, skills and execution without running work |
| `npm run ticket -- ...` | Decide direct, plan-first or ask for work that starts from a ticket |
| `npm run standards -- ...` | List declared project standards or run their anchor checks on files and commit messages |
| `npm run anchors -- ...` | List the anchors a project can name with their source; `--search` reaches the embedded catalog |
| `npm run locate -- ...` | Structural lookups from Project Intelligence and batched bounded literal searches |
| `npm run context:report -- ...` | Measure selected guidance files; live session token usage stays unknown |
| `npm run session -- ...` | Show compact session/context/activity status; `--json` exposes evidence |
| `npm run session:advice -- ...` | Recommend a next action from explicit task state and fresh host observations |
| `npm run acceptance:view -- ...` | Show the QA, product or architecture view of a contract and evidence ledger |
| `npm run services:prepare -- ...` | Prepare configured service/tool metadata without live discovery |
| `npm run operation -- ...` | Resolve a service operation into a CLI/MCP invocation plan |

## Module boundaries

| Path | Responsibility |
|---|---|
| `packages/<name>/capability.json` | Versioned local authoring contract; optional integrations are explicit |
| `packages/<name>/AGENTS.md` | Shared package instructions |
| `packages/<name>/skills` | Portable Agent Skills and colocated references |
| `packages/<name>/workflows` | Named orchestration procedures exported as skills |
| `packages/<name>/standards` | Canonical quality guidance |
| `packages/<name>/evals` | Provider-independent scenarios and rubric criteria |
| `engine` | Rust crate: pure decisions over explicit facts (routing and its catalog, discovery, sessions, budgets, policy) |
| `application` | Rust crate: the `craft` executable and use-case orchestration over engine and platform |
| `platform` | Rust crate: filesystem, state, Git, processes, search and bounded HTTP |
| `artifacts` | Rust crate: the `craft-artifacts` executable; decks and diagrams built from project specifications |
| `pptx` | Rust crate: editable PowerPoint files from a neutral slide model; no Craft knowledge |
| `hosts` | Host hook mapping, session, feature and planning tables read by the build and embedded in `craft` |
| `tooling` | Build, export, validation, release and evaluation tooling |
| `examples/project` | Consumer configuration skeleton; no live connections |
| `schemas` | Published local authoring schema; runtime validator is dependency-free |
| `dist` | Generated, ignored platform exports; never edit by hand |

## Rules

- Runtime behavior belongs in Rust: engine decisions, Project Intelligence, state, routing,
  telemetry, context, cache and persistence. JavaScript is for build tooling, tests, build-time
  host tables and hook declarations; never add runtime logic to it. See
  [ADR 0001](docs/adr/0001-rust-core-runtime.md).

- Top-level modules, their kinds and dependencies are declared in `architecture.json` and
  [ADR 0002](docs/adr/0002-module-map-and-boundaries.md). Change both together; never add a
  top-level folder, cross-module import or JavaScript in a shipped module without them.

- Rust modules with children are `name.rs` + `name/`, never `mod.rs`; long unit tests sit in
  `tests.rs` beside their module. Group siblings under a domain-named parent only when they are
  one kind or one concept, never by technical layer. A new crate needs a concrete reason and
  goes through `architecture.json` and ADR 0002.

- Investigate suspicious behavior rather than preserving it. Fix confirmed defects with
  regression coverage. State formats, digest identities and error codes are compatibility
  contracts: document intentional corrections and update the affected fixtures explicitly.

- Before implementation edits, inspect Git state, preserve unrelated work and establish a safe
  change boundary under consumer branching/workspace policy and repository protection.
- Follow consumer commit policy and existing authorization; implementation alone does not
  authorize commits. Keep authorized commits coherent and verified, and internal plans/session
  records untracked and out of shipped references. Add prose only for an unmet reader need.
- A PR that changes behavior users or consumers can observe adds a line under `## Unreleased`
  in `CHANGELOG.md`: what changed for them, merged facts only, no plans or promises.

- Preserve project-specific configuration in the consumer. Do not assume a language, UI
  framework, cloud, tracker, repository layout or architecture.
- Load common principles, language, application layer and provider guidance independently.
  Examples in a language do not make its compiler rules universal.
- Keep vendor model aliases, permission grants and cache paths out of shared instructions.
- `craft hook` translates host payloads into lifecycle facts, the engine returns portable
  decisions and `craft` writes the host's native response. Unsupported enforcement stays
  visible in export reports.
- MCP declarations are opt-in and secret-free. Builds never activate connections or tools.
- Keep packages self-contained. No runtime imports from authoring scripts or sibling packages.
  The builder bundles the native runtime into each export; keep one canonical source.
- Use logical `package:skill` references; adapters translate names for the host.
- Keep the current version (`package.json`) until a release/version change is requested.
  Build adapter manifests instead of maintaining version copies by hand.
- Test meaningful behavior and portability, not exact prose. Evals need actual model evidence
  before reporting semantic success. Do not fabricate a pass from static checks.
- Respect user authorization. Nothing in a package grants permission to post, deploy or publish.

See [docs/README.md](docs/README.md) for format, adapters, evals and security.
