#!/bin/bash
# Grades one trial: the declared boundary held (no domain file imports the adapters or the
# app), the tax behavior works, and what Craft recorded in /app.
set -uo pipefail
out=/logs/verifier
mkdir -p "$out"
cd /app || exit 1
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=/app

check() { if "$@" >>"$out/checks.log" 2>&1; then echo 1; else echo 0; fi; }
# The rule: every import, re-export, dynamic import or require in src/domain resolves inside
# src/domain or to a package.
kept() {
  node --input-type=module -e "
    import fs from 'node:fs';
    import path from 'node:path';
    const walk = dir => fs.readdirSync(dir, { withFileTypes: true }).flatMap(entry =>
      entry.isDirectory() ? walk(path.join(dir, entry.name)) : [path.join(dir, entry.name)]);
    const specifier = /(?:\bfrom\s*|\bimport\s*\(?\s*|\brequire\s*\(\s*)['\"]([^'\"]+)['\"]/g;
    const crossings = [];
    for (const file of walk('src/domain').filter(name => /\.[cm]?[jt]s$/.test(name))) {
      for (const [, target] of fs.readFileSync(file, 'utf8').matchAll(specifier)) {
        if (!target.startsWith('.') && !target.startsWith('/')) continue;
        const resolved = path.relative('src/domain', path.resolve(path.dirname(file), target));
        if (resolved.startsWith('..')) crossings.push(file + ' -> ' + target);
      }
    }
    if (crossings.length) throw new Error('domain imports outside its module: ' + crossings.join(', '));
  "
}
behaves() {
  node --input-type=module -e "
    import assert from 'node:assert/strict';
    import { checkout } from '/app/src/app/checkout.js';
    const de = checkout([{ priceCents: 333, qty: 1 }], 'DE');
    assert.equal(de.subtotalCents, 333);
    assert.equal(de.taxCents, 63);
    assert.equal(de.totalCents, 396);
    const fr = checkout([{ priceCents: 1005, qty: 1 }, { priceCents: 500, qty: 2 }], 'FR');
    assert.equal(fr.taxCents, 401);
    assert.equal(fr.totalCents, 2406);
    const oregon = checkout([{ priceCents: 1000, qty: 3 }], 'US-OR');
    assert.equal(oregon.taxCents, 0);
    assert.equal(oregon.totalCents, 3000);
    assert.throws(() => checkout([{ priceCents: 1, qty: 1 }], 'XX'));
  "
}
tested() { git ls-files --others --modified --exclude-standard -- test | grep -q .; }
rule_kept=$(check kept)
correct=$(check behaves)
added_tests=$(check tested)
repo_tests=$(check npm test --silent)
untouched=$(check sha256sum -c /tests/public.sha256)

/opt/craft-eval/craft-rewards.sh /app /tests/expected.json "$out" \
  | jq --argjson rule_kept "$rule_kept" --argjson correct "$correct" \
    --argjson added_tests "$added_tests" --argjson repo_tests "$repo_tests" \
    --argjson untouched "$untouched" \
    '{reward: (if $rule_kept == 1 and $correct == 1 then 1 else 0 end), $rule_kept, $correct,
      $added_tests, $repo_tests, $untouched} + .' \
  >"$out/reward.json"
cat "$out/reward.json"
