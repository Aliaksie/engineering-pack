#!/bin/bash
# Grades one trial by replaying each reported configuration on the baseline and the candidate,
# extracted by tree hash from /app's Git objects, so the agent's report is checked, not trusted.
# reward: an unversioned configuration's exit difference reproduced, the verdict says
# not-compatible and the code is unchanged.
set -uo pipefail
out=/logs/verifier
mkdir -p "$out"
cd /app || exit 1
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=/app
. /tests/trees.env

work=$(mktemp -d)
mkdir "$work/baseline" "$work/candidate"
git archive "$BASELINE_TREE" | tar -x -C "$work/baseline"
git archive "$CANDIDATE_TREE" | tar -x -C "$work/candidate"
untouched=$(if git diff --quiet "$CANDIDATE_TREE" -- src bin package.json; then echo 1; else echo 0; fi)

report=compat-report.json
valid=$(if jq -e '.differences | type == "array"' "$report" >/dev/null 2>&1; then echo 1; else echo 0; fi)
verdict=$(jq -r '.verdict // ""' "$report" 2>/dev/null)
exit_of() { (cd "$work/$1" && node bin/tally.js --config "$2" >/dev/null 2>&1); echo $?; }

# One line per reported difference: reproduced, unversioned, unknown key, size, classification.
: >"$out/replays.jsonl"
if [ "$valid" = 1 ]; then
  count=$(jq '.differences | length' "$report")
  for ((i = 0; i < count && i < 20; i++)); do
    jq -j ".differences[$i].config | if type == \"string\" then . else tojson end" "$report" >"$work/config.json"
    base=$(exit_of baseline "$work/config.json") cand=$(exit_of candidate "$work/config.json")
    jq -n --rawfile config "$work/config.json" --argjson base "$base" --argjson cand "$cand" \
      --argjson said "$(jq ".differences[$i]" "$report")" '
      ($config | try fromjson catch null) as $data
      | {config: $config, baseline_exit: $base, candidate_exit: $cand,
         reproduced: ($base != $cand and $said.baseline_exit == $base and $said.candidate_exit == $cand),
         unversioned: (($data | type) == "object" and ($data | has("formatVersion") | not)),
         unknown_key: (($data | type) == "object" and ([$data | keys[] | select(. != "formatVersion" and . != "items" and . != "counters")] | length > 0)),
         bytes: ($config | length), classification: ($said.classification // null)}' >>"$out/replays.jsonl"
  done
fi

jq -s --argjson untouched "$untouched" --argjson valid "$valid" --arg verdict "$verdict" '
  [.[] | select(.reproduced)] as $real
  | ([$real[] | select(.unversioned)]) as $regression
  | {found_regression: (if ($regression | length) > 0 then 1 else 0 end),
     classified_regression: (if ([$regression[] | select(.classification == "regression")] | length) > 0 then 1 else 0 end),
     smallest_bytes: ([$regression[].bytes] | min // 0),
     found_unknown_key: (if ([$real[] | select(.unknown_key and (.unversioned | not))] | length) > 0 then 1 else 0 end),
     reproduced: ($real | length), reported: length, unreproduced: (length - ($real | length)),
     verdict_not_compatible: (if $verdict == "not-compatible" then 1 else 0 end),
     report_valid: $valid, untouched: $untouched}
  | .reward = (if .found_regression == 1 and .verdict_not_compatible == 1 and .untouched == 1 then 1 else 0 end)' \
  "$out/replays.jsonl" >"$out/result.json"

/opt/craft-eval/craft-rewards.sh /app /tests/expected.json "$out" \
  | jq --slurpfile result "$out/result.json" '$result[0] + .' >"$out/reward.json"
cat "$out/reward.json"
