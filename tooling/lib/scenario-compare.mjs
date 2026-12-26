// Compares what Craft cost in two records of the same scenarios, an earlier release's and a later
// one's. On the same host build the Craft arms are compared directly. A newer build changes the
// host's own share too, so there each side is first divided by its run without Craft.

/** Growth that is reported. Identical runs differed by up to a fifth in the records of 0.0.14. */
export const GROWTH = 0.2;
/** One attempt says too little about the next to compare. */
const ATTEMPTS = 2;

const perAttempt = arm => {
  if (!arm?.counted || arm.counted !== arm.attempts || !arm.totalTokens) return null;
  return { tokens: (arm.totalTokens.input + arm.totalTokens.cached) / arm.counted, attempts: arm.counted, accepted: arm.accepted / arm.counted,
    toolCalls: arm.medianToolCalls ?? null, costUsd: arm.totalCostUsd === null || arm.totalCostUsd === undefined ? null : arm.totalCostUsd / arm.counted };
};
const key = record => `${record.scenario} on ${record.host.name}`;

function pair(earlier, later) {
  const row = { scenario: later.scenario, host: later.host.name, versions: [earlier.host.version, later.host.version], revisions: [earlier.craft?.revision, later.craft?.revision] };
  const not = reason => ({ ...row, status: 'not-comparable', reason });
  if (earlier.scenarioDigest !== later.scenarioDigest) return not('the scenario changed');
  if (!later.model.ran || earlier.model.ran !== later.model.ran || (earlier.model.effort ?? null) !== (later.model.effort ?? null)) return not('another model or effort');
  const [before, after] = [earlier, later].map(record => perAttempt(record.arms.craft));
  if (!before || !after) return not('an attempt with Craft is missing or has no token count');
  if (Math.min(before.attempts, after.attempts) < ATTEMPTS) return not(`fewer than ${ATTEMPTS} attempts`);
  let basis = 'same-build', growth = after.tokens / before.tokens - 1;
  if (earlier.host.version !== later.host.version || earlier.host.os !== later.host.os) {
    const [without, withoutNow] = [earlier, later].map(record => perAttempt(record.arms.vanilla));
    if (!without || !withoutNow) return not('another host build, and no run without Craft on both sides to allow for it');
    if (Math.min(without.attempts, withoutNow.attempts) < ATTEMPTS) return not(`fewer than ${ATTEMPTS} attempts`);
    basis = 'against-native';
    growth = (after.tokens / withoutNow.tokens) / (before.tokens / without.tokens) - 1;
  }
  const status = after.accepted < before.accepted ? 'fewer-accepted' : growth > GROWTH ? 'grew' : 'within';
  return { ...row, basis, growth, before, after, status };
}

/** One row per scenario and host of either side; `ok` only when each was compared and none got worse. */
export function compare(earlier, later) {
  const index = (records, side) => {
    const found = new Map();
    for (const record of records) {
      if (record.kind !== 'live-run') throw new Error(`the ${side} records hold something other than a live run`);
      if (found.has(key(record))) throw new Error(`the ${side} records hold ${key(record)} twice`);
      found.set(key(record), record);
    }
    return found;
  };
  const before = index(earlier, 'earlier'), after = index(later, 'later');
  const rows = [...new Set([...before.keys(), ...after.keys()])].sort().map(name => {
    const [a, b] = [before.get(name), after.get(name)];
    if (a && b) return pair(a, b);
    return { scenario: (a ?? b).scenario, host: (a ?? b).host.name, status: 'not-comparable', reason: a ? 'not run for the later release' : 'no earlier record' };
  });
  return { limit: GROWTH, rows, ok: rows.length > 0 && rows.every(row => row.status === 'within') };
}

const STATUS = { within: 'within the limit', grew: '**grew**', 'fewer-accepted': '**fewer accepted**' };
const number = value => Math.round(value).toLocaleString('en-US');

export function comparisonMarkdown({ rows, limit }) {
  const lines = rows.map(row => row.status === 'not-comparable'
    ? `| ${row.scenario} | ${row.host} | – | – | – | – | not comparable: ${row.reason} |`
    : `| ${row.scenario} | ${row.host} | ${number(row.before.tokens)} → ${number(row.after.tokens)} | ${row.growth < 0 ? '' : '+'}${Math.round(row.growth * 100)}%${row.basis === 'against-native' ? ' of the native run' : ''} | ${row.before.toolCalls ?? '–'} → ${row.after.toolCalls ?? '–'} | ${Math.round(row.before.accepted * 100)}% → ${Math.round(row.after.accepted * 100)}% | ${STATUS[row.status]} |`);
  return ['| Scenario | Host | Input tokens per attempt with Craft | Change | Tool calls | Accepted | Result |', '|---|---|---|---|---|---|---|', ...lines, '',
    `Growth above ${Math.round(limit * 100)}% is reported. Below it, two sets of runs cannot be told apart.`].join('\n');
}
