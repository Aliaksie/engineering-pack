import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { compare, comparisonMarkdown } from '../tooling/lib/scenario-compare.mjs';

const repository = fileURLToPath(new URL('../', import.meta.url));
const arm = (tokens, extra = {}) => ({ attempts: 2, counted: 2, accepted: 2, medianToolCalls: 5, totalCostUsd: null, totalTokens: { input: tokens / 2, cached: tokens * 1.5, output: 10 }, ...extra });
const record = (craft, { vanilla, version = '1.0.0', ...extra } = {}) => ({ kind: 'live-run', scenario: 's', scenarioDigest: 'd', host: { name: 'Codex CLI', version, os: 'linux x64' },
  model: { id: 'm', effort: 'low', ran: 'm' }, craft: { revision: 'r' }, arms: { craft: arm(craft), ...(vanilla ? { vanilla: arm(vanilla) } : {}) }, ...extra });
const one = (a, b) => compare([a], [b]).rows[0];

test('on one host build growth above the limit is reported, noise and savings are not', () => {
  assert.deepEqual([one(record(100), record(119)).status, one(record(100), record(125)).status, one(record(100), record(60)).status], ['within', 'grew', 'within']);
  assert.equal(one(record(100), record(125)).before.tokens, 100);
  assert.equal(compare([record(100)], [record(125)]).ok, false);
  assert.match(comparisonMarkdown(compare([record(100)], [record(125)])), /100 → 125 \| \+25% .*\*\*grew\*\*/);
});

test('a newer host build is allowed for by the run without Craft, or nothing is concluded', () => {
  // Host and Craft both use twice the tokens: Craft's own share is unchanged.
  const doubled = one(record(150, { vanilla: 100 }), record(300, { vanilla: 200, version: '1.1.0' }));
  assert.deepEqual([doubled.status, doubled.basis, doubled.growth], ['within', 'against-native', 0]);
  assert.equal(one(record(150, { vanilla: 100 }), record(200, { vanilla: 100, version: '1.1.0' })).status, 'grew');
  assert.match(one(record(150), record(150, { version: '1.1.0' })).reason, /no run without Craft/);
});

test('fewer accepted results are reported whatever the tokens', () => {
  const worse = record(50, { arms: { craft: arm(50, { accepted: 1 }) } });
  assert.equal(one(record(100), worse).status, 'fewer-accepted');
});

test('what cannot be compared is named and never passes', () => {
  const reasons = [
    [record(100, { scenarioDigest: 'x' }), /scenario changed/],
    [record(100, { model: { id: 'n', effort: 'low', ran: 'n' } }), /another model/],
    [record(100, { model: { id: 'm', effort: 'high', ran: 'm' } }), /another model/],
    [record(100, { model: { id: 'm', effort: 'low', ran: null } }), /another model/],
    [record(100, { arms: { craft: arm(100, { counted: 1 }) } }), /missing/],
    [record(100, { arms: { craft: arm(100, { totalTokens: null }) } }), /no token count/],
    [record(100, { arms: { craft: arm(100, { attempts: 1, counted: 1, accepted: 1 }) } }), /fewer than 2/],
  ];
  for (const [later, reason] of reasons) {
    const result = compare([record(100)], [later]);
    assert.match(result.rows[0].reason, reason);
    assert.equal(result.ok, false);
  }
  assert.match(compare([record(100)], []).rows[0].reason, /not run for the later/);
  assert.match(compare([], [record(100)]).rows[0].reason, /no earlier/);
  assert.equal(compare([], []).ok, false);
  assert.throws(() => compare([record(1), record(1)], []), /twice/);
});

test('the command reads records or folders and fails on growth', t => {
  const folder = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-compare-'));
  t.after(() => fs.rmSync(folder, { recursive: true, force: true }));
  for (const [name, tokens] of [['before', 100], ['same', 105], ['more', 200]]) {
    fs.mkdirSync(path.join(folder, name));
    fs.writeFileSync(path.join(folder, name, 'r.json'), JSON.stringify(record(tokens)));
  }
  fs.writeFileSync(path.join(folder, 'before', 'older.json'), '{"kind":"summary"}');
  const cli = (...args) => spawnSync(process.execPath, [path.join(repository, 'tooling/eval-scenario.mjs'), 'compare', ...args], { cwd: folder, encoding: 'utf8' });
  assert.deepEqual([cli('before', 'same').status, cli('before', path.join('more', 'r.json')).status, cli('before').status], [0, 1, 2]);
});
