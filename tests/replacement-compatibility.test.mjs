import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { acceptanceView, contractDigest } from './acceptance-view.mjs';

const load = name => JSON.parse(fs.readFileSync(new URL(`../examples/evals/replacement-compatibility/${name}.json`, import.meta.url), 'utf8'));
const current = { kind: 'environment', identity: 'tally-v1-against-candidate-3f2a1c0' };

// One record per compared input: the same criterion and ledger every reader's view reads.
function fixture() {
  const contract = load('contract'), probes = load('probes');
  const record = (checkId, execution, artifact) => ({ id: `compare-${checkId}`, criterionIds: ['existing-configs'],
    scope: ['cli'], contract: contractDigest(contract), binding: current, checkId, kind: 'manual', artifact,
    observedAt: '2026-12-10T00:00:00Z', reporter: 'example verifier', basis: 'Same input on baseline and candidate',
    support: 'verified', execution });
  const records = [
    record('legacy-items', 'failed', 'legacy.json {"items":[1]}: baseline exit 0 prints 1; candidate exit 2 "unknown key items"'),
    record('trailing-comma', 'passed', 'comma.json: baseline exit 0, candidate exit 2; accepted by decision trailing-comma'),
    record('empty-config', 'failed', 'empty.json (0 bytes): baseline exit 0 with no output; candidate exit 1'),
  ];
  for (const probe of probes) probe.evidenceIds = [`compare-${probe.id}`];
  return { contract, probes, current, evidence: { formatVersion: 1, records } };
}
function project(view, { probes, ...input }) {
  const response = acceptanceView(view, view === 'qa' ? { ...input, probes } : input);
  assert.equal(response.ok, true, JSON.stringify(response));
  return response.result;
}

test('QA sees each compared input with its own outcome under one criterion', () => {
  const input = fixture();
  const qa = project('qa', input);
  assert.equal(qa.criteria[0].id, 'existing-configs');
  assert.equal(qa.criteria[0].acceptance, 'failed');
  const executions = Object.fromEntries(qa.probes.map(probe => [probe.id, probe.records[0].execution]));
  assert.deepEqual(executions, { 'legacy-items': 'failed', 'trailing-comma': 'passed', 'empty-config': 'failed' });
  assert.deepEqual(qa.unexploredCriterionIds, []);
  assert.equal(qa.coverage.complete, false);
});

test('product and architecture readers see the same criterion, the accepted change and the open decision', () => {
  const input = fixture();
  const product = project('product', input), architecture = project('architecture', input);
  for (const field of ['contract', 'criteria', 'decisions', 'coverage']) assert.deepEqual(product[field], architecture[field]);
  assert.equal(product.criteria[0].acceptance.status, 'failed');
  assert.deepEqual(product.unresolvedDecisions.map(decision => decision.id), ['empty-config']);
  const accepted = product.decisions.find(decision => decision.id === 'trailing-comma');
  assert.equal(accepted.resolved, true);
  assert.match(accepted.description, /because/);
});

test('fixing the regression alone leaves the claim blocked until the open difference is decided', () => {
  const input = fixture();
  input.evidence.records = input.evidence.records.map(record => ({ ...record, execution: 'passed' }));
  assert.equal(project('product', input).coverage.complete, false);
  input.contract.decisions = input.contract.decisions.map(decision => ({ ...decision, resolved: true }));
  input.evidence.records = input.evidence.records.map(record => ({ ...record, contract: contractDigest(input.contract) }));
  assert.equal(project('product', input).coverage.complete, true);
});

test('a comparison against another candidate build does not carry over', () => {
  const input = fixture();
  input.evidence.records = input.evidence.records.map(record => ({ ...record, execution: 'passed' }));
  input.contract.decisions = input.contract.decisions.map(decision => ({ ...decision, resolved: true }));
  input.evidence.records = input.evidence.records.map(record => ({ ...record, contract: contractDigest(input.contract) }));
  const view = project('qa', { ...input, current: { ...current, identity: 'tally-v1-against-candidate-9b7e4d1' } });
  assert.equal(view.coverage.complete, false);
  assert.ok(view.probes.every(probe => probe.records[0].freshness === 'stale'));
});
