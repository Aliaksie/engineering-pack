# Releasing

`packages/` on `main` is the source. Two generated branches serve installation:
`distribution` (stable) and `distribution-next` (candidate). CI publishes every change on `main`
to `distribution-next`; a versioned release also promotes its attested bundle to
`distribution`. Nothing is published to npm.

`package.json` holds the pack version. Capability manifests, runtime metadata and the Cargo
workspace version (with its `Cargo.lock` entries) are synchronized projections: `npm run version:sync -- patch|minor|major|<x.y.z>` updates them
and `npm run version:check` rejects drift. Marketplace identifiers stay `craft-capabilities`
(Claude) and `engineering-pack` (Codex, Gemini).

## Candidate branch

Every successful push to `main` (or **CI → Run workflow** on `main`) runs the **Publish**
job. It downloads the packaged bundles from the same run and replaces `distribution-next` with
one commit without parents, naming the source revision, so the branch holds one set of native
executables however often it is published. The push leases the tip the job read and fails if
the branch moved meanwhile; a bundle identical to the tip publishes nothing. Only that job has write
permission; pull requests and forks cannot publish.

The history limit of `distribution-next` is one commit: a fresh clone downloads one bundle, about
32 MiB at 0.0.14, and the job prints the figure at each publish. `distribution` keeps its history,
so a full clone of it grows with every release: its `.git` was 178 MiB after 23
commits, against 32 MiB for a shallow one.

The branch must contain:

```text
.claude-plugin/marketplace.json  → claude/plugins/<package>/
.agents/plugins/marketplace.json → codex/packages/<package>/
gemini-extension.json            → skills/ + packages/
jetbrains/                       → project rule and portable resources
```

Never edit the generated branch by hand. To reproduce it locally:

```sh
npm run check
npm run build:distribution
claude plugin validate ./dist/distribution --strict
```

## Versioned release

1. In a PR, run `npm run version:sync -- <bump>` and rename `CHANGELOG.md`’s `## Unreleased`
   section to the version, editing its entries into release notes. Run `npm run docs:hosts`:
   the version change drops "not yet released" from that release's
   [verified hosts](INSTALL.md#verified-hosts).
2. After merging, run **Release → Run workflow** on `main`.

### Host checks

Before the release PR, check the current build of each shipped host against a distribution
built from the release's `main` revision, and add one record per host session to
`hosts/verified.json`: host build, date, operating system, Craft release and revision, how it
was installed, the kind of check, how the session ran (`mode`), what was taken away from it
(`condition`, such as an unavailable runtime), each feature as worked, failed, not delivered or unverified,
and a public link to the evidence (the PR or issue that reports the run). A release-notes
review records the host builds read and no feature results. Run `npm run docs:hosts`;
`npm run check:docs-hosts` fails while the guide differs from the records. For a safety
policy result, `enforcement` says per execution path whether the host handed the call to Craft and
what became of the call; a check that ran only the adapter names no event. Keep earlier
records: the guide lists them by release, so a reader on an older release still finds the
builds it was checked with.

A host with `"commitment": "every-release"` in `hosts/verified.json` is promised to be run for
each release: its row says "not run yet" until a record of an ordinary session for that release
exists. Changing a commitment is a decision about the promise, never a result of a run. Update
`limitations` with what a run showed, and set `fixedIn` to the release that removes one.
`untrustedFolder` says what the host does to Craft's hooks in a folder nobody trusted: from a session,
with its build and date, from the host's documentation, or `not-recorded`. Run it again when a host
changes how it handles trust.
`surfaces` holds what is known of an app such as Claude Desktop or claude.ai. `worked` and `failed` need a
session in that very app; everything else is what its documentation says. These entries change no
host's support level.
A record that saw something go wrong which its release then fixed gets `fixedIn` as well, so the
guide does not show the defect as a result of that release.

For each host that ran, include one session in the ordinary install, one with the bundled
runtime unavailable (move a package's `support/native-bin` aside) and, where the host keeps
one, one without a session transcript. State a supported version only where a host build is
known to be required, with its reason; a run shows compatibility with the build exercised
only. A host that documents a manifest field for its version range (Claude Code's `engines`)
gets a declaration only when such a bound exists and every supported host build accepts the
field.

### Cost check

Before the release PR, run `contract-migration`, `loyalty-implementation` and `rollout-remedy` on Claude
Code and Codex, and the last two on Copilot CLI, OpenCode and Antigravity, with the same build, two attempts each, and
[compare](EVALUATION.md#compare-with-an-earlier-release) each with the last release's record of the same
model. Commit the new records in `evals/records/` and list them in [Findings](FINDINGS.md). For a
scenario that grew, repeat the run; if it stays, reduce it or give the reason in the release PR. The runs
use the maintainer's accounts, and no workflow starts them. The fixed part, such as the skill listing and
hook output, has its own [ceilings in CI](CONTRIBUTING.md#overhead-budget).

### What the workflow does

The workflow validates the version, changelog and tag absence, runs workflow linting, dependency
security checks, CodeQL and `npm run check`. It builds and tests release `craft` on Linux
x86-64 and arm64, macOS Apple Silicon and Windows x86-64, and runs every host's registered hook
command from its installed export under that host's shells on Linux x86-64, macOS and Windows
([installed hosts](CONTRIBUTING.md#installed-hosts)). It then archives the adapter
bundles, the distribution and the four native bundles, each native bundle with its CycloneDX
bill of materials (`engineering-pack-<version>-native-<target>.cdx.json`), and adds
`native-release.json`, provenance and `SHA256SUMS`. The release notes list each target's executable size and the share its
compiled tree-sitter grammars take, an upper bound read from the static libraries the build
links; `native-release.json` carries the bytes per library. They also list the installed size and
the executables of every host export (`node tooling/install-size.mjs dist`), which CI's
**Package** job prints whenever it packages the bundles. Before publication it creates GitHub artifact attestations for every
asset. It pushes only the `vX.Y.Z` tag, refreshes
`distribution-next` at that revision, publishes the GitHub Release once every asset
is uploaded and then promotes the release to `distribution` (below). It never bumps
versions, commits to `main` or forces a ref other than `distribution-next`. The repository must allow the workflow token to
write tags, releases and both installation branches.

Consumers can verify a downloaded asset against this repository's build identity:

```sh
gh attestation verify <downloaded-asset> --repo Aliaksie/engineering-pack
```

The workflow uses GitHub OIDC and artifact attestations for this public repository; it needs
no signing secret or paid service. Native executables are not code-signed or notarized;
attestations and checksums establish build identity and integrity, not a platform signature.

### Stable promotion

After the GitHub Release is published, the Release workflow calls **Promote**. It downloads
that release's `distribution` archive, checks it against `SHA256SUMS` and its artifact
attestation, confirms that the `vX.Y.Z` tag resolves to the revision in `PROVENANCE.txt`, and
commits the archive's tree onto the current `distribution` tip. The push is a fast-forward: if
`distribution` moved during the run, it fails and nothing changes. Stable therefore holds the
exact released bytes, not a rebuild. `distribution-next` keeps following `main`.

**Promote → Run workflow** on `main` repeats this for any published release, optionally with
the expected `distribution` SHA. Use it to retry a failed promotion or to roll stable back to
an earlier attested release; history is never rewritten and promoting the same release again
changes nothing. Promotion does not convert private state that a newer release already wrote.

### Recovery

A failure before the tag push changes nothing remote. After it, the tag stays: never move,
delete or re-version it. Recovery artifacts are kept for 14 days. Verify that the tag resolves
to the recorded revision and the checksums match, then retry only the missing step (branch
update, asset upload or publishing the draft) as an explicitly authorized action. Rerunning
the workflow refuses the existing tag.

## Benchmarking a native candidate

The **Performance** workflow measures `main` after merge on all four platforms and tracks
results in Bencher; see [CONTRIBUTING](CONTRIBUTING.md#performance). It does not gate a
release: check the dashboard for open alerts before dispatching one. To measure a candidate
export locally, run `.github/benchmarks/suite.mjs` against it.
