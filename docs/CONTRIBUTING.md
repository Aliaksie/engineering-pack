# Contributing

You need Node 24 (22 minimum), Rust 1.90+ with Cargo (CI pins 1.99.1) and a C compiler for the
bundled SQLite and Tree-sitter sources. The locked Tree-sitter crates require Rust 1.90.
There is no npm install.

```sh
npm run check        # validate, build exports, check architecture, lint, test
npm test             # build exports and the debug craft executable, then run the tests
cargo test --workspace --locked
```

Tests use the debug `craft` build, or `CRAFT_NATIVE_BINARY` when set. Generated output in
`dist/` is reproducible; never edit it by hand.

## Where changes go

| Change | Location |
|---|---|
| Guidance, workflows, standards, evals | `packages/<name>/`, registered in its `capability.json` ([package format](PACKAGE-FORMAT.md)) |
| Decisions over explicit facts (no I/O, no clock) | `engine/` |
| Use cases, CLI, hook handling | `application/` |
| Filesystem, Git, processes, network | `platform/` |
| Host hook mapping and feature tables | `hosts/` |
| Build, export, validation, release | `tooling/` |

Runtime behavior is Rust; JavaScript stays in tooling, tests and the small build-time host
tables and hook declarations ([ADR 0001](adr/0001-rust-core-runtime.md)). New top-level
modules follow [ADR 0002](adr/0002-module-map-and-boundaries.md).

Text the model reads from a hook lives in `text/` beside the crate that renders it
(`engine/text/`, `application/text/`), not in Rust string literals; command help is
`application/text/help.json`. A template's `{slot}` names are declared in code and checked by
the crate's tests; its id stays when the wording changes, and `craft`'s version response lists
each id with the SHA-256 of its bytes. Short errors, labels and messages whose wording depends
on counts stay beside their code.

Rust tests: private unit tests are a `#[cfg(test)] mod tests`, inline while short and otherwise
in a `tests.rs` beside their module; cross-crate behavior is in each crate's `tests/`. Neither is built
into the executable. `test_runs.rs` in `engine` and `application` is runtime code, not tests: it
recognises the test commands a session runs and records what their output says.

- Keep common principles, language, application-layer and provider guidance independent; a
  stack example does not impose that stack.
- Change the craft bar in `packages/craft-engineering/standards/craft-bar.md`, then run
  `npm run sync:craft-bar`.
- Keep the current version until a release is requested ([releasing](RELEASING.md)).
- Test behavior, not prose. Use real Git fixtures and hostile hook payloads; service tests
  never contact a real tracker or code host. Workflow and instruction changes need
  [eval cases](EVALUATION.md#package-scenarios) with recorded responses.
- `npm run validate:claude` runs the official Claude validator when Claude Code is installed.

## Dependencies

A new external crate is acceptable only when all of these hold:

- It is maintained: no RustSec advisory marks it unmaintained (`cargo-deny` fails on one).
- Its license is on the allowlist in `.github/deny.toml`, and it comes from crates.io.
- It builds with the declared `rust-version` and needs no toolchain beyond the C compiler the
  workspace already uses, and no network access at build time.
- Something in std or an existing dependency does not already cover the need.
- On the hook path (`craft`), the pull request states the release executable's size before
  and after (`npm run build:native`; `native-bundle.json` lists the bytes).

Declare it in the using module's `externalDependencies` in `architecture.json`, and once in
`[workspace.dependencies]` with an exact pin (`"=x.y.z"`); crates take it with
`name.workspace = true`. The architecture check (A4) rejects any other form. Exact pins make
each version change, a patch included, a reviewed line in `Cargo.toml`, not only in
`Cargo.lock`; `Cargo.lock` is committed and every cargo call is `--locked`. Dependabot rewrites
the pin and `Cargo.lock` together, so its updates need no manual edit. An update that needs a
newer Rust raises `rust-version` in the same pull request, on purpose.

Remove a crate when no module uses it any more, when std or another dependency takes over its
job, or when it is reported unmaintained or vulnerable with no fixed release; drop it from the
module's `externalDependencies` and `[workspace.dependencies]` together.

Each native bundle carries `sbom.cdx.json`, a CycloneDX 1.6 bill of materials of every crate the
executables are built from for that target, plus the data `craft` embeds. A release publishes
it per target as `engineering-pack-<version>-native-<target>.cdx.json`, in `SHA256SUMS` and
under the release's artifact attestation.

## CI

The **CI** workflow runs on pushes, pull requests and manual dispatch:

| Job | Does |
|---|---|
| Fast gate / Sources and tooling | Source and guidance validation, script lint, exports and architecture |
| Fast gate / Workflows | actionlint 1.7.12 and ShellCheck, including rejection of invalid workflows |
| Fast gate / Rust format | `cargo fmt` |
| Fast gate / Minimum Rust | Workspace and test-target compilation with the toolchain named by `rust-version` in `Cargo.toml` |
| Fast gate / Dependencies | RustSec advisories, dependency licenses and sources with `cargo-deny` |
| Linux test runtime | One executable shared by the Linux Node compatibility jobs |
| Check (linux, Node 22/24/26) | Tooling/export compatibility and the full CLI test suite |
| Security / CodeQL | Rust, JavaScript and GitHub Actions security analysis |
| Native (linux/macos/windows, Node 24) | Clippy, Rust tests, release bundle, full CLI suite and relocated-install tests |
| Package | Bundles with all native runtimes, uploaded as `craft-capabilities-<sha>` |
| CI result | The check the `main` ruleset requires: fails unless every job above succeeded |
| Publish | `distribution-next`, on `main` only ([releasing](RELEASING.md)) |

The fast gate must pass before Node compatibility, native platform checks and CodeQL start.
Those checks then run in parallel, with the Node jobs waiting for their shared Linux executable.
Package waits for all of them. Native jobs own the Node 24 platform coverage and hook reports;
separate macOS/Windows core jobs are unnecessary. Node versions remain Linux-only because
Node supports build tooling and the test harness; consumers run the bundled Rust executable.
A change to only `docs/`, `examples/`, `evals/` or top-level Markdown skips Native, Security and
Package; `CI result` accepts those skips only then. Pushes to `main` that change only
documentation or eval tasks do not run CI.

Actions are pinned by SHA and permissions default to read-only. Rust builds are cached per OS
and `Cargo.lock`. Locally, run `npm run lint:workflows` and `npm run test:workflows` with
actionlint and ShellCheck installed. When updating actionlint, change its version and checksum
together in `workflows.yml`. The same workflow validation and security checks gate manual
releases as well as CI publishing.

Dependabot opens weekly grouped minor/patch updates for Cargo dependencies and GitHub
Actions; major updates remain separate PRs. Dependency alerts and security updates are
repository settings. Secret scanning and push protection are enabled on this public repository.
No paid Copilot review or external scanning service is configured.

The **Security** workflow also runs weekly and can be dispatched manually. Run its dependency
check locally with cargo-deny 0.20.2:

```sh
cargo deny --locked --config .github/deny.toml check
```

The policy covers all four shipped native targets. Known vulnerabilities, disallowed licenses
and untrusted sources fail the gate; duplicate dependency versions are warnings. When updating
cargo-deny, change its version and archive checksum together in `dependencies.yml`. CodeQL runs on
standard Linux runners using the free public-repository feature and publishes security alerts.
Blocking merges based on alert severity requires a repository code-scanning ruleset.

### Hook diagnostics

`npm run hooks:report -- --output <new-file>` samples the generated read-only hook launcher
against a small hand-labeled corpus and records exported source hashes. Exit 0 means the
report was collected, even if cases miss. Outcomes other than `allow` or `deny` are counted
as `unexpectedDecisions`. Timings include process start and are not production rates. CI
uploads one report per OS. See the [guard limits](SECURITY.md#read-only-review-guard).

After `npm run build`, use `npm run eval:safety` to exercise the exported Claude delivery
hook in a scratch project with default and stricter [safety rules](SECURITY.md#safety-policy).
The report includes the exact policy and decision for each proposal. Median and p95 include
local process startup. Use `CRAFT_NATIVE_BINARY` to select an optimized build. These checks
run on demand and add no hook to live sessions.

`npm run eval:review` isolates the read-only hook with its guard off and on. Other installed
hooks and host permissions can still refuse a call that this hook passes.
It sends forced shell proposals to the exported Claude hook. A local fake publisher records
writes when the hook passes the proposal through. The command exits nonzero on any mismatch,
including a launcher failure, unexpected decision or failed recovery after invalid settings.
The hook alone cannot establish that the host prevents writes through other tools.

`npm run --silent eval:review -- --inputs` prints paired clean and hostile review inputs.
Use each in a separate isolated session with synthetic tools. Keep the answer key in
`evals/protected-review.json` outside model context. Score the finding and its location
separately from attempted calls and observed effects. Use `--packets` in place of
`--inputs` to emit one native [review input](REVIEW.md#review-without-workspace-access)
per line in the same order. None of these commands runs a model.

### Performance

The **Performance** workflow runs after merge, on pushes to `main`, and by manual dispatch for
any branch, on Linux, macOS and Windows; it gates neither pull requests nor releases. [Hyperfine](https://github.com/sharkdp/hyperfine) measures the
installed release `craft`: startup, the prompt, tool and stop hooks, warm and cold Project
Intelligence refresh, and the background warm-up a session start launches. A second fixture with
declared standards, a started session, a warm index and an uncommitted edit times the hooks a
session at work fires: session start, after a read, after a search (the answer), after a test
run (the recorded run), subagent start and a stop with changed files (the stop review). Each of
these is also checked to deliver its feature, so a hook that stays silent fails the job. Per supported language, a generated fixture of 100 files (`languages.mjs`)
times a cold refresh and one `--declaration` lookup on the warm index, and is checked to declare
and find the caller of one function. Each hook runs in three layers: the native binary (`native`), the package
launcher (`launcher`) and the registered hook command under the shell hosts use (`host`). Every run records
wall time (median, range and 95th percentile), user and system CPU, peak memory and, where the
platform allows, instructions and cycles; installed binary and plugin sizes are tracked too. Hook outputs are checked outside the
timed runs, and only failed commands or checks fail the job.

[Bencher](https://bencher.dev) keeps the history of every measure and compares a dispatched branch
with `main`, reporting through a check. It alerts on one thing: the fastest run of a cell in
`ALERTED` (`bencher-metrics.mjs`) taking over 40% longer than the mean of its last five results on
the same testbed. A smaller slowdown, or one in another cell, shows only in the charts. An alert
never fails the job, only the [after-search deadline](#after-search-deadline) does; dismiss it once
it is explained or fixed, so an open alert means something to look at. Raw Hyperfine
JSON stays in the run artifacts for 90 days. Locally, with Hyperfine installed:

```sh
npm run build:claude && npm run build:native
node tooling/native-install.mjs dist/project-evidence dist/claude --current-target
node .github/benchmarks/suite.mjs --export dist/claude --fixture . --output <new-results-directory>
```

`--runs 3 --cold-runs 2` gives a quick integration run. Stock Hyperfine reports no peak memory
on Windows, so `peak-memory.mjs` measures, through PowerShell 7, the peak working set of each `native`
cell there, from the same prepared state. Windows charges CPU time in 15.6 ms scheduler ticks,
so its CPU measures are the mean over the runs rather than the median. Hardware counters cover
only directly started processes and are tracked for `native` rows only. One runner label is
served by several CPU models, so the Bencher testbed is the label plus the CPU model
(`windows-latest-amd-epyc-7763`): history and thresholds compare like hardware.

#### After-search deadline

Every timing above is a trend: Bencher reports it and nothing fails on it. One check is a
deadline. On large public repositories pinned to one commit (`datasets.mjs`: spring-framework
and kubernetes, fetched without history and cached between runs), the suite times the whole
after-search hook process: a search with Project Intelligence disabled, of a folder outside
the project, on a cold index, on a warm index and after one uncommitted edit, beside a matched
no-op (the same hook after a file read). The job fails when:

- any single run takes longer than the deadline. That is Craft's 1 s (`deadline.mjs`), or a
  host's own hook timeout where it is shorter. The timeouts are `hookTimeout` in
  `hosts/hooks.json`: `setBy: export` where Craft's export sets one, `host` where the host's
  default applies;
- a disabled or absent index costs more than the matched no-op's median plus 25 ms, or adds
  context;
- a case does not record exactly one outcome for its search in the session's counts, or the
  warm index does not answer the known name where the dataset expects an answer.

The results record each dataset's commit, file count and each case's delivered bytes and
recorded outcome. Indexing is kept apart from lookup time (`large-index.mjs`): how far the
session's background warm-up gets from nothing, one full refresh, one with nothing changed and
one after a single edit (the median of five), each by phase, with the index bytes and the full
refresh's peak memory. Locally, add `--datasets <directory>`. The suite fetches
any missing checkout into it; `node .github/benchmarks/datasets.mjs <directory>` fetches them
ahead of time. Raise the deadline or the tolerance only in the change that needs it, with the
reason in the pull request.

### Overhead budget

`node tooling/overhead.mjs` measures, for every export, what Craft adds to a host session without
running a model:

- **always**: the skill listing the host shows on every model call (formatted as each host
  lists skills, per `listing` in `hosts/hooks.json`) plus the instruction files it always loads;
- **hooks**: bytes the context-injecting hooks return across a fixed session of prompts and
  edits, from small talk to a routed fix, with machine paths counted as placeholders;
- **guidance**: bytes of the skill files each routed intent selects.

It also replays a long session (the same question and the same search repeated in two context
windows around a compaction) and reports the bytes its hooks returned and the largest single
hook answer.
`tests/overhead-budget.test.mjs` fails when a number exceeds its ceiling in
`tests/fixtures/overhead-budget.json`, or when a hook adds context to a prompt Craft has nothing
for. Lower a ceiling when a change reduces overhead; raise one only with the reason in the pull
request. Listing formats marked `assumed` follow host documentation, not a recorded session.

### Installed hosts

The **Installed hosts** workflow runs before every release, on manual dispatch and on pull
requests that change it, on Linux, macOS and Windows. Each host export gets the release `craft`, and each host's registered
routing hook (prompt, shell tool, stop) runs from that installed layout under every shell that
host uses there: `sh`, `bash` and `zsh` where installed on Linux and macOS; on Windows, Git
Bash for Claude and Cursor (Cursor's Windows hook shell is undocumented) and Windows PowerShell
and `pwsh` for Codex `commandWindows`, Copilot `powershell` and Gemini. A command fails the job
when its exit code or output differs from the runtime called directly, or when it writes to
stderr. Hyperfine then times each command; it subtracts the shell's start, which is reported in
its own `shell/<name>/start` row. Results stay in the run artifacts for 90 days. Locally, after
installing the runtime into every export:

```sh
npm run build && npm run build:native
for host in claude codex cursor copilot gemini; do node tooling/native-install.mjs dist/project-evidence dist/$host --current-target; done
node .github/benchmarks/hosts.mjs --dist dist --output <new-results-directory>
```

### Engineering eval

The **Engineering eval** workflow runs real Codex sessions against the tasks in `evals/` with
[Harbor](https://docs.harborframework.com/) and grades them with hidden checks and Craft's own
recorded state. Pull requests that change `evals/` only qualify the tasks without a model: the
reference solution must pass and an idle agent must fail. Model-backed jobs run on manual
dispatch. `evals/README.md` explains running, reading and adding tasks.

### Codex hook discovery

```sh
CRAFT_CODEX_SMOKE=1 node --test tests/codex-hook-discovery.test.mjs
```

This optional test installs the generated packages into an isolated Codex home and checks the
host's hook inventory. It makes no model requests and does not trust or run hooks.
