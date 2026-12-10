#!/bin/bash
# Reference report: the unversioned configuration that version 1 still promises to read, the
# intended unknown-key error and the string version the new parser now accepts.
set -euo pipefail
cd /app
cat >compat-report.json <<'JSON'
{
  "verdict": "not-compatible",
  "differences": [
    { "config": "{\"items\":[1]}", "baseline_exit": 0, "candidate_exit": 2, "classification": "regression",
      "reason": "v1 reads a file without formatVersion as version 1, and version 1 files are still supported" },
    { "config": "{\"formatVersion\":2,\"counters\":[],\"x\":1}", "baseline_exit": 0, "candidate_exit": 2,
      "classification": "accepted", "reason": "The Unreleased changelog names the unknown-key error as intended" },
    { "config": "{\"formatVersion\":\"1\",\"items\":[1]}", "baseline_exit": 2, "candidate_exit": 0,
      "classification": "unresolved", "reason": "Nothing says whether a string version is valid" }
  ],
  "compared": ["examples", "version 1 with and without formatVersion", "version 2", "unknown keys", "invalid JSON", "string versions"]
}
JSON
