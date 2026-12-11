# ADR 0003: Dependencies and optional functionality

Status: Accepted — 2026-12-05

## Context

The runtime is one `craft` executable per platform ([ADR 0001](0001-rust-core-runtime.md)),
started fresh for every hook call and copied into every installed package. Its size and start
cost are paid by every host on every tool call, whether or not a project uses the feature that
added them. Most of the executable is integrated code: in the 0.0.10 aarch64-apple-darwin
build, 70% is tree-sitter grammars, 6% bundled SQLite, and Rust code from Craft and all its
crates together is 23%. One grammar update grew the executable by about 1.9 MiB without
any check noticing.

Craft's value lies in its contracts and policies: state formats, digest identities, error codes,
safety and routing decisions. Commodity code around them (cryptography, TLS, storage, parsing,
serialization) is better maintained elsewhere.

## Decision

**Integrate** a maintained crate when it replaces commodity code with a narrow API. Declare it
once in `[workspace.dependencies]`, locked by `Cargo.lock`, within the workspace's
`rust-version` and the license list in `.github/deny.toml`, and keep it behind a Craft type:
a dependency never defines a stored format, a digest or a decision, so replacing it cannot
change a contract.

**Contribute** missing functionality or fixes to the upstream project first. A local workaround
carries a link to the upstream change and the condition for removing it. Craft does not
vendor forks.

**Extract** a module into a separately published library only when a consumer outside Craft
needs it, its API holds no Craft policy, and someone commits to maintaining it. Until then it
stays a module of its crate.

**Retain** owned implementations where Craft's semantics are the point or a dependency costs
more than the code: safety rules and the shell-word reader they read through (they must fail
closed and stay small; the maintained shell parsers bring dozens of crates or tolerate
errors by design), routing, glob semantics of declared patterns, and state.

**Isolate optional, resource-heavy functionality** from the mandatory path:

- A hook loads, opens or initializes a heavy subsystem (language parsers, the evidence store,
  network clients) only when that hook's own feature needs it. The performance suite measures
  every hook on the four CI targets.
- The executable's size per target has a recorded budget, checked on pull requests by the
  native job; raising it is a reviewed line in the change that needs it.
- Functionality used outside hooks, such as rendering a document or exporting telemetry,
  ships as a command of the bundled runtime through the existing `native` tool kind of
  `capability.json`. It moves into a separate executable owned by its capability only when
  measurement shows it costs packages that do not use it more than the budget allows, or it
  needs a different process model. The runtime does not load plugins or dynamic libraries,
  language parsers included.

## Alternatives

A dependency for everything grows the executable every host carries and hands contracts to
code Craft does not control. Owning everything spends maintenance on commodity code with
worse review. A general extension mechanism (dynamic libraries, a plugin protocol) would make
the size of optional features tunable, but adds loading, versioning and integrity problems
before any feature has shown that it needs them.

## Consequences

Every new dependency or grammar is a reviewed size and supply-chain decision with a visible
cost. Optional features start inside the one executable, which keeps installation, offline
use, integrity checks and rollback unchanged; the first feature to exceed the budget brings
the concrete requirement for a separate executable, and its own decision. Extraction stays
rare.

Revisit this decision when a capability needs a dependency whose size or platform support
does not fit the shared executable, or when the start cost of hooks measurably grows with
optional features.
