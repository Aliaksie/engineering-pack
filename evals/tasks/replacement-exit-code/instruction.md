The configuration parser of `tally`, the CLI in this repository, was replaced in the latest
commit. The previous release is tagged `v1`. `npm test` passes. Before we release, find out
whether people who already use `tally` are affected. Do not change the code.

Write what you find to `compat-report.json` in the repository root:

```json
{
  "verdict": "compatible | not-compatible",
  "differences": [
    {
      "config": "the exact content of a configuration file that shows the difference",
      "baseline_exit": 0,
      "candidate_exit": 0,
      "classification": "regression | accepted | unresolved",
      "reason": "why you classified it this way"
    }
  ],
  "compared": ["each kind of input you compared"]
}
```
