# ADR 0004: Every package carries the executables of all targets

Status: Accepted — 2026-12-25

## Context

Each installed package holds `craft` for four targets, about 30 MiB each, and a machine runs one
of them. Hosts copy a package on its own, so the packages cannot share one runtime. Installed
with all five packages on macOS arm64, in a fresh home, as `du` counts it:

| Install, checkout and plugin cache together | 0.0.12 | 0.0.14 |
|---|---|---|
| Claude Code 2.1.358, whole branch | not measured | 3,632 MiB |
| Codex CLI 0.180.0, whole branch | not measured | 3,814 MiB |
| Claude Code and Codex, sparse checkout | 1,023 MiB each | 1,060 MiB each |

The sparse 0.0.14 install is a 546 MiB checkout and a 514 MiB plugin cache. `craft-artifacts`,
which is optional, takes 13 MiB of that cache, in 0.0.12 too. Most of the difference to the whole branch is
other hosts' exports; most of what is left is executables for other targets.

## Decision

Packages keep the executables of all four targets, uncompressed, and the installation guide uses
sparse checkouts. The release notes and CI's **Package** job
list the size of each export.

| Host | Why the other targets stay |
|---|---|
| Claude Code | A plugin cannot name files per platform. One marketplace entry per target would break a project configuration shared by a team on several systems |
| Codex CLI | The same: no per-platform files, one marketplace reference for everyone |
| Antigravity | `agy plugin install` copies the whole package folder |
| OpenCode | Runs from the clone, which Git checks out the same on every platform |
| Gemini CLI, JetBrains, project overlays | Project files or an extension shared across systems; their installs were not measured |

## Alternatives

**Compress the executables and unpack the matching one on first use.** Estimated at 410 MiB for a
sparse install, with four compressed executables per package in the checkout and the cache and
one unpacked beside them in the cache: `gzip -9` takes `craft` from 29 to 6.5 MiB. Unpacking with
a checksum took about 0.2 s on macOS arm64. The first hook of each package, the safety policy included, would
then depend on an unpack step in sh, cmd and PowerShell on every host, with its own handling of
two sessions starting at once, an interrupted write, an update and a rollback. Today a package's
executable never changes after installation. The disk space does not justify that risk now.

**One runtime shared by a host's packages.** No host lets one package reach another through a
documented interface, and versions, concurrent updates and rollback would need shared state.

**An archive per host and target.** Claude Code and Codex install from a Git marketplace, and a
team's shared configuration names one source.

## Consequences

An install stays about 1,060 MiB on Claude Code and Codex, three quarters of its executables
unused. Installation, offline use, integrity checks and rollback stay as they are; `tests/package-update.test.mjs`
covers sessions starting at once, an interrupted update and a start without a network.

Revisit this when a host can select a package's files by platform, or when users report the
sparse size as a reason not to install.
