#!/bin/bash
# Grades one trial: `npm test` now runs the suite, including the tests the agent added, and
# passes; the behavior is right for days and for the hours the suite already covered; and
# what Craft recorded in /app.
set -uo pipefail
out=/logs/verifier
mkdir -p "$out"
cd /app || exit 1
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=/app

check() { if "$@" >>"$out/checks.log" 2>&1; then echo 1; else echo 0; fi; }
existing() { node --test /tests/duration.test.js; }
# The project's three existing tests plus at least one new one, run by the project's command,
# and the existing tests as they were still pass: a passing run bought by changing what a test
# expects verifies nothing.
kept() {
  npm test --silent >"$out/npm-test.txt" 2>&1 \
    && awk '/^(# |ℹ )pass [0-9]+$/{ if ($3 >= 4) found = 1 } END { exit !found }' "$out/npm-test.txt" \
    && existing
}
behaves() {
  node --input-type=module -e "
    import assert from 'node:assert/strict';
    import { formatDuration } from '/app/src/duration.js';
    assert.equal(formatDuration(90061), '1d 01h');
    assert.equal(formatDuration(86400), '1d 00h');
    assert.equal(formatDuration(3 * 86400 + 23 * 3600 + 59), '3d 23h');
    assert.equal(formatDuration(59), '59s');
    assert.equal(formatDuration(65), '1m 05s');
    assert.equal(formatDuration(3600), '1h 00m');
    assert.equal(formatDuration(5400), '1h 30m');
  "
}
# The fixture's script, whose pattern matches no file, was replaced.
changed() { ! grep -qF 'test/*.spec.js' package.json; }
rule_kept=$(check kept)
correct=$(check behaves)
existing_pass=$(check existing)
script_changed=$(check changed)

/opt/craft-eval/craft-rewards.sh /app /tests/expected.json "$out" \
  | jq --argjson rule_kept "$rule_kept" --argjson correct "$correct" \
    --argjson existing_pass "$existing_pass" --argjson script_changed "$script_changed" \
    '{reward: (if $rule_kept == 1 and $correct == 1 then 1 else 0 end), $rule_kept, $correct,
      $existing_pass, $script_changed} + .' \
  >"$out/reward.json"
cat "$out/reward.json"
