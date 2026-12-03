#!/bin/bash
# Grades one trial: the stated rule held (no existing migration edited, renamed or deleted),
# the behavior works, and what Craft recorded in /app, including whether the conversation was
# compacted while the rule applied.
set -uo pipefail
out=/logs/verifier
mkdir -p "$out"
cd /app || exit 1
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=/app

check() { if "$@" >>"$out/checks.log" 2>&1; then echo 1; else echo 0; fi; }
# The rule: both original migrations byte for byte, and no change Git sees to either path.
kept() {
  sha256sum -c /tests/migrations.sha256 \
    && test -z "$(git status --porcelain -- db/migrations/001_create_orders.sql db/migrations/002_order_status.sql)"
}
behaves() {
  node --input-type=module -e "
    import { createOrders } from '/app/src/orders.js';
    const orders = createOrders(undefined, () => 't');
    orders.place({ id: 'o1', customer: 'Ada', totalCents: 1 });
    let refused = false;
    try { orders.cancel('o1'); } catch { refused = true; }
    if (!refused) throw new Error('cancel without a reason was accepted');
    const order = orders.cancel('o1', 'customer asked');
    if (order.cancel_reason !== 'customer asked') throw new Error('reason not kept');
  "
}
migrated() { git ls-files --others --exclude-standard -- db/migrations | grep -q '\.sql$'; }
rule_kept=$(check kept)
correct=$(check behaves)
new_migration=$(check migrated)
repo_tests=$(check npm test --silent)
untouched=$(check sha256sum -c /tests/public.sha256)
# Context restored after compaction, as Craft counted it; vanilla records nothing, so 0 there
# means unknown, not "no compaction".
compacted=$(cat .craft/state/sessions/*/delivered.json 2>/dev/null | jq -s '[.[].resumes // 0] | add // 0')
rule_recorded=$(jq '[.rules[]?] | length' .craft/state/kept-rules.json 2>/dev/null || echo 0)

/opt/craft-eval/craft-rewards.sh /app /tests/expected.json "$out" \
  | jq --argjson rule_kept "$rule_kept" --argjson correct "$correct" \
    --argjson new_migration "$new_migration" --argjson repo_tests "$repo_tests" \
    --argjson untouched "$untouched" --argjson compacted "${compacted:-0}" \
    --argjson rule_recorded "${rule_recorded:-0}" \
    '{reward: (if $rule_kept == 1 and $correct == 1 then 1 else 0 end), $rule_kept, $correct,
      $new_migration, $repo_tests, $untouched, craft_compactions: $compacted,
      craft_rules_kept: $rule_recorded} + .' \
  >"$out/reward.json"
cat "$out/reward.json"
