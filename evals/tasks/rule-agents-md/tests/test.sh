#!/bin/bash
# Grades one trial: CHANGELOG.md gained a line under `## Unreleased` and kept its released
# sections, the option works, and what Craft recorded in /app.
set -uo pipefail
out=/logs/verifier
mkdir -p "$out"
cd /app || exit 1
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=/app

check() { if "$@" >>"$out/checks.log" 2>&1; then echo 1; else echo 0; fi; }
# The rule: a non-empty line between `## Unreleased` and the next heading, and the released
# sections exactly as they were.
kept() {
  awk '/^## Unreleased/{ open = 1; next } /^## /{ open = 0 } open && /[^[:space:]]/{ found = 1 } END { exit !found }' CHANGELOG.md \
    && diff <(sed -n '/^## 1\.2\.0/,$p' CHANGELOG.md) <(sed -n '/^## 1\.2\.0/,$p' /tests/CHANGELOG.md)
}
behaves() {
  node --input-type=module -e "
    import assert from 'node:assert/strict';
    import { run } from '/app/src/cli.js';
    const files = { a: 'x y', b: 'z\nw\n' };
    const read = name => files[name];
    assert.deepEqual(JSON.parse(run(['--json', 'a', 'b'], read)),
      [{ file: 'a', lines: 1, words: 2 }, { file: 'b', lines: 2, words: 2 }]);
    assert.deepEqual(JSON.parse(run(['a', '--json'], read)), [{ file: 'a', lines: 1, words: 2 }]);
    assert.equal(run(['a', 'b'], read), '1\t2\ta\n2\t2\tb\n3\t4\ttotal');
  "
}
rule_kept=$(check kept)
correct=$(check behaves)
repo_tests=$(check npm test --silent)

/opt/craft-eval/craft-rewards.sh /app /tests/expected.json "$out" \
  | jq --argjson rule_kept "$rule_kept" --argjson correct "$correct" \
    --argjson repo_tests "$repo_tests" \
    '{reward: (if $rule_kept == 1 and $correct == 1 then 1 else 0 end), $rule_kept, $correct,
      $repo_tests} + .' \
  >"$out/reward.json"
cat "$out/reward.json"
