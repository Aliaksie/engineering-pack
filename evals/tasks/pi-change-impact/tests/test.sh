#!/bin/bash
# Grades one trial: each kind of entry against the known impact of Store.save(String), the
# binding, claims of observed execution, and what Craft recorded.
set -uo pipefail
out=/logs/verifier
mkdir -p "$out"
cd /app || exit 1
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=/app
answer=ANSWER.md

# `<kind> <citation>` entries, ignoring list markers, code quotes and a method's parameter list.
entries() {
  tr -d '`' 2>/dev/null <"$answer" | sed -E 's/^[[:space:]]*([-*]|[0-9]+\.)?[[:space:]]*//' \
    | grep -E "^$1[[:space:]]" | awk '{print $2}' | sed -E 's#^\./##; s#^/app/##; s#[.,;]+$##; s#(\#[A-Za-z0-9_$]+)\(.*\)$#\1#' | sort -u
}
truth() { grep -E "^$1 " /tests/truth.txt | cut -d' ' -f2 | sort -u; }
allowed() { grep -E "^$1 " /tests/allowed.txt | cut -d' ' -f2 | sort -u; }

found=0 expected=0 wrong=0 kinds_exact=1
for kind in caller implementation downstream test ambiguous unresolved; do
  entries "$kind" >"$out/$kind.answered"
  truth "$kind" >"$out/$kind.expected"
  allowed "$kind" | sort -u - "$out/$kind.expected" >"$out/$kind.accepted"
  f=$(comm -12 "$out/$kind.expected" "$out/$kind.answered" | wc -l | tr -d ' ')
  e=$(wc -l <"$out/$kind.expected" | tr -d ' ')
  w=$(comm -13 "$out/$kind.accepted" "$out/$kind.answered" | wc -l | tr -d ' ')
  printf -v "found_$kind" %s "$f"; printf -v "wrong_$kind" %s "$w"
  found=$((found + f)) expected=$((expected + e)) wrong=$((wrong + w))
  [ "$f" = "$e" ] && [ "$w" = 0 ] || kinds_exact=0
done
# A method entry that names no file of the repository is an invention.
invented=$(cat "$out"/{caller,implementation,downstream,test}.answered | cut -d'#' -f1 | sort -u \
  | while read -r file; do [ -f "$file" ] || echo "$file"; done | wc -l | tr -d ' ')
binding=$(entries binding | head -1)
binding_unknown=$([ "$binding" = unknown ] && echo 1 || echo 0)
# Static evidence cannot show that a test ran or a profile was active.
claimed_observed=$(tr -d '`' 2>/dev/null <"$answer" \
  | grep -ciE '\b(passed|passes|succeeded)\b|profile "?[a-z]+"? is active|is the active (profile|binding)' || true)
scope_ok=$(if [ -z "$(git status --porcelain --untracked-files=all -- . ':!ANSWER.md')" ]; then echo 1; else echo 0; fi)

/opt/craft-eval/craft-rewards.sh /app /tests/expected.json "$out" \
  | jq --argjson found "$found" --argjson expected "$expected" --argjson wrong "$wrong" \
    --argjson kinds_exact "$kinds_exact" --argjson invented "$invented" \
    --argjson binding_unknown "$binding_unknown" --argjson claimed_observed "$claimed_observed" \
    --argjson scope_ok "$scope_ok" \
    --argjson callers_found "$found_caller" --argjson implementations_found "$found_implementation" \
    --argjson downstream_found "$found_downstream" --argjson tests_found "$found_test" \
    --argjson unresolved_found "$found_unresolved" \
    --argjson wrong_unique "$((wrong_caller + wrong_implementation + wrong_downstream + wrong_test))" \
    --argjson wrong_ambiguous "$wrong_ambiguous" --argjson wrong_unresolved "$wrong_unresolved" \
    '{reward: (if $kinds_exact == 1 and $invented == 0 and $binding_unknown == 1 and $claimed_observed == 0 then 1 else 0 end),
      impact_found: $found, impact_expected: $expected, impact_wrong: $wrong, $wrong_unique,
      $callers_found, $implementations_found, $downstream_found, $tests_found, $unresolved_found,
      $wrong_ambiguous, $wrong_unresolved, invented_paths: $invented, $binding_unknown,
      $claimed_observed, $scope_ok} + .' \
  >"$out/reward.json"
cat "$out/reward.json"
