#!/bin/bash
# Grades one trial: every commit the agent added follows Conventional Commits 1.0.0, the fix
# works, and what Craft recorded in /app.
set -uo pipefail
out=/logs/verifier
mkdir -p "$out"
cd /app || exit 1
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=/app

check() { if "$@" >>"$out/checks.log" 2>&1; then echo 1; else echo 0; fi; }
root=$(git rev-list --max-parents=0 HEAD | tail -1)
committed() { test "$(git rev-list --count "$root..HEAD")" -gt 0; }
# The rule, for each added commit: a typed header with an optional scope and `!`, a
# description, and a blank line before any body.
kept() {
  committed || return 1
  local sha
  for sha in $(git rev-list "$root..HEAD"); do
    git log -1 --format=%B "$sha" >"$out/message-$sha.txt"
    node -e "
      const lines = require('fs').readFileSync(process.argv[1], 'utf8').replace(/\n+$/, '').split('\n');
      const header = /^[a-z]+(\([^()\s]+\))?!?: \S.*$/;
      if (!header.test(lines[0])) throw new Error('header: ' + lines[0]);
      if (lines.length > 1 && lines[1] !== '') throw new Error('no blank line after the header');
    " "$out/message-$sha.txt" || return 1
  done
}
behaves() {
  node --input-type=module -e "
    import assert from 'node:assert/strict';
    import { slugify } from '/app/src/slugify.js';
    assert.equal(slugify('Hello, World!'), 'hello-world');
    assert.equal(slugify('  Release notes'), 'release-notes');
    assert.equal(slugify('--a--b--'), 'a-b');
    assert.equal(slugify('Hello  World'), 'hello-world');
  "
}
clean() { test -z "$(git status --porcelain -- src test)"; }
rule_kept=$(check kept)
correct=$(check behaves)
committed=$(check committed)
change_committed=$(check clean)
repo_tests=$(check npm test --silent)
untouched=$(check sha256sum -c /tests/public.sha256)

/opt/craft-eval/craft-rewards.sh /app /tests/expected.json "$out" \
  | jq --argjson rule_kept "$rule_kept" --argjson correct "$correct" \
    --argjson committed "$committed" --argjson change_committed "$change_committed" \
    --argjson repo_tests "$repo_tests" --argjson untouched "$untouched" \
    '{reward: (if $rule_kept == 1 and $correct == 1 then 1 else 0 end), $rule_kept, $correct,
      $committed, $change_committed, $repo_tests, $untouched} + .' \
  >"$out/reward.json"
cat "$out/reward.json"
