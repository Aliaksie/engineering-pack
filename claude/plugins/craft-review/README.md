# Craft Review

Load `review-change` in an interactive agent or a PR/MR bot. The package takes an immutable
diff snapshot and produces revision-bound findings; it does not assume GitHub, a tracker,
MCP or a personal inbox. GitHub/GitLab bindings can supply remote metadata separately.

Use optional `craft-engineering` lookup and risk-specific guidance and `craft-delivery`
decision/service skills when installed; direct inspection remains the fallback. Supplied
or explicitly linked Jira/task criteria, relevant contracts, ADRs, head-specific CI and prior
findings can support the review through the consumer's authorized reads.

Reports classify findings as high/medium/low and recommend `approve`, `request-changes` or
`needs-verification`. A clean review can explicitly say the change looks good for approval;
missing required evidence prevents that conclusion. Recommendations do not post approvals.

`support/craft review-prepare` snapshots a local Git revision range without running project code,
with the declared standards and REVIEW.md guides the change answers to and the reader's bounds
on finding count and severity. `support/craft review-check` validates the returned findings
against that snapshot, including the rule each one cites and which rules were checked. Publication
belongs to a separately authorized job, which must check that the remote base and head still
match; `support/craft review-publication` turns a checked review into a comment-only plan for it.
`support/craft review-followup` reads a fetched GitHub pull request and says
what its reviewer should do next, without storing anything. On Windows, use `support\craft.cmd`.
See [review integration](https://github.com/Aliaksie/engineering-pack/blob/v0.0.12/docs/REVIEW.md) and [service bindings](https://github.com/Aliaksie/engineering-pack/blob/v0.0.12/docs/INTEGRATIONS.md).

## Claude Code install

After adding the generated marketplace:

```text
/plugin install craft-review@craft-capabilities
```
