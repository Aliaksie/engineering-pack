import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { nativeCommand, run } from './craft.mjs';

const layouts = path.join(path.dirname(fileURLToPath(import.meta.url)), 'fixtures', 'acceptance', 'import');

// Feature files are not a tests-folder file shape; the checkout gets this one when it is made.
const REFUNDS = `Feature: Refunds

  Background:
    Given a paid order

  Scenario: Full refund before shipping
    Given the order has not shipped
    When the customer asks for a refund
    Then the whole amount is returned

  Scenario Outline: Partial refund
    When the customer returns <items> items
    Then <amount> is returned

    Examples:
      | items | amount |
      | 1     | 10     |
`;

// A Git checkout holding the fixture specifications, as a consumer repository keeps them.
function fixture(t) {
  const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-acceptance-import-')));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  fs.cpSync(layouts, root, { recursive: true });
  fs.mkdirSync(path.join(root, 'features'));
  fs.writeFileSync(path.join(root, 'features', 'refunds.feature'), REFUNDS);
  const git = (...args) => {
    const result = spawnSync('git', ['-C', root, '-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.test', ...args], { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr); return result.stdout.trim();
  };
  git('init', '-q'); git('add', '.'); git('commit', '-qm', 'fixture');
  const command = (name, ...args) => run([name, '--root', root, ...args]);
  const snapshot = () => Object.fromEntries(fs.readdirSync(root, { recursive: true }).filter(name => !name.startsWith('.git') && !name.startsWith('.craft'))
    .map(name => [name, fs.statSync(path.join(root, name)).isFile() ? fs.readFileSync(path.join(root, name), 'utf8') : null]));
  return { root, command, snapshot };
}

const ALL = ['--spec', './specs/001-cancel-order/', '--spec', 'features/refunds.feature', '--change', 'openspec/changes/add-two-factor'];

test('each layout reaches one draft contract with its source file and line, and no specification is written', t => {
  const { root, command, snapshot } = fixture(t);
  const before = snapshot();
  const result = command('acceptance-import', ...ALL, '--out', path.join(root, 'contract.json'));
  assert.deepEqual(result.criteria.map(c => [c.id, `${c.path}:${c.line}`, c.change]), [
    ['001-cancel-order/us1-as1', 'specs/001-cancel-order/spec.md:11', null],
    ['001-cancel-order/us1-as2', 'specs/001-cancel-order/spec.md:12', null],
    ['001-cancel-order/FR-001', 'specs/001-cancel-order/spec.md:18', null],
    ['001-cancel-order/FR-002', 'specs/001-cancel-order/spec.md:19', null],
    ['refunds/full-refund-before-shipping', 'features/refunds.feature:6', null],
    ['refunds/partial-refund', 'features/refunds.feature:11', null],
    ['auth/user-login/valid-credentials', 'openspec/specs/auth/spec.md:11', null],
    ['auth/user-login/invalid-credentials', 'openspec/changes/add-two-factor/specs/auth/spec.md:21', 'modified'],
    ['auth/two-factor-login/one-time-code-required', 'openspec/changes/add-two-factor/specs/auth/spec.md:8', 'added'],
  ]);
  assert.deepEqual(result.history.map(h => [h.id, h.reason.split(' ')[0]]),
    [['auth/user-login/invalid-credentials', 'superseded'], ['auth/legacy-tokens', 'removed']]);
  assert.deepEqual(result.review, []);
  const contract = JSON.parse(fs.readFileSync(path.join(root, 'contract.json'), 'utf8'));
  assert.deepEqual(contract, result.contract);
  assert.equal(contract.criteria[0].description,
    '**Given** an unshipped order, **When** the customer cancels it, **Then** the order is cancelled and the payment is refunded');
  assert.deepEqual(contract.decisions.map(d => [d.id, d.blocking, d.resolved]),
    [['clarify:cancellation-window-not-specified', true, false]]);
  // Only the draft was added.
  assert.deepEqual(Object.keys(snapshot()).filter(name => !(name in before)), ['contract.json']);
  for (const [name, text] of Object.entries(before)) assert.equal(snapshot()[name], text, name);
});

test('the draft never replaces a specification', t => {
  const { root } = fixture(t);
  const target = path.join(root, 'specs', '001-cancel-order', 'spec.md');
  const before = fs.readFileSync(target, 'utf8');
  const outcome = nativeCommand(['acceptance-import', '--root', root, '--spec', 'specs/001-cancel-order', '--out', target], { structured: true });
  assert.notEqual(outcome.exitCode, 0);
  assert.match(outcome.stderr, /is a specification this import read/);
  assert.equal(fs.readFileSync(target, 'utf8'), before);
});

test('the draft refuses any other spelling or link of a specification', { skip: process.platform === 'win32' }, t => {
  const { root } = fixture(t);
  const spec = path.join(root, 'specs', '001-cancel-order', 'spec.md');
  const before = fs.readFileSync(spec, 'utf8');
  const link = path.join(root, 'draft.json');
  fs.linkSync(spec, link);
  const targets = [link];
  // A case-insensitive filesystem reaches the specification under another case too.
  const upper = path.join(root, 'specs', '001-cancel-order', 'SPEC.MD');
  if (fs.existsSync(upper)) targets.push(upper);
  for (const target of targets) {
    const outcome = nativeCommand(['acceptance-import', '--root', root, '--spec', 'specs/001-cancel-order', '--out', target], { structured: true });
    assert.notEqual(outcome.exitCode, 0, target);
    assert.match(outcome.stderr, /is a specification this import read/);
  }
  assert.equal(fs.readFileSync(spec, 'utf8'), before);
});

test('a folder outside a changes directory is refused with the layout it takes', t => {
  const { root } = fixture(t);
  const outcome = nativeCommand(['acceptance-import', '--root', root, '--change', 'openspec/specs/auth'], { structured: true });
  assert.notEqual(outcome.exitCode, 0);
  assert.match(outcome.stderr, /<folder>\/changes\/<change>/);
});

test('every view names the source of each criterion and shows a revised specification; a re-import keeps open decisions', t => {
  const { root, command } = fixture(t);
  const session = ['--session', 'host-session'];
  const out = path.join(root, '.craft-draft.json');
  command('acceptance-import', ...ALL, '--out', out);
  command('task-start', ...session, '--task', 'cancel', '--goal', 'Cancel orders', '--contract', out);
  for (const view of ['qa', 'product', 'architecture']) {
    const shown = command('acceptance-view', ...session, '--view', view);
    const criterion = shown.criteria.find(c => c.id === 'auth/user-login/invalid-credentials');
    assert.deepEqual(criterion.sources.map(s => [s.kind, s.reference, s.status, s.revised]),
      [['specification', 'openspec/changes/add-two-factor/specs/auth/spec.md:21', 'proposed', false]], view);
    assert.deepEqual(shown.revisedSources, { sourceIds: [], criterionIds: [] }, view);
  }
  const product = command('acceptance-view', ...session, '--view', 'product');
  assert.deepEqual(product.unresolvedDecisions.map(d => d.id), ['clarify:cancellation-window-not-specified']);

  // The product owner settles the window in the specification; the feature file changes too.
  const spec = path.join(root, 'specs', '001-cancel-order', 'spec.md');
  fs.writeFileSync(spec, fs.readFileSync(spec, 'utf8').replace('[NEEDS CLARIFICATION: cancellation window not specified]', '24 hours of ordering'));
  const revised = command('acceptance-view', ...session, '--view', 'qa');
  assert.deepEqual(revised.revisedSources.criterionIds,
    ['001-cancel-order/us1-as1', '001-cancel-order/us1-as2', '001-cancel-order/FR-001', '001-cancel-order/FR-002']);

  // A reviewer's own decision on the bound task survives the re-import; the settled marker does not.
  const contract = JSON.parse(fs.readFileSync(out, 'utf8'));
  contract.decisions.push({ id: 'refund-fees', description: 'Who pays the return shipping', blocking: true, resolved: false });
  fs.writeFileSync(out, JSON.stringify(contract));
  command('task-start', ...session, '--task', 'cancel', '--goal', 'Cancel orders', '--contract', out);
  const again = command('acceptance-import', ...session, ...ALL);
  assert.deepEqual(again.revision.modified, ['001-cancel-order/FR-001']);
  assert.equal(again.revision.evidence, 'stale');
  assert.deepEqual(again.contract.decisions.map(d => d.id), ['refund-fees']);
});

test('a story draft in the contract shape starts a task and keeps its open decision in every view', t => {
  const { root, command } = fixture(t);
  const draft = path.join(path.dirname(fileURLToPath(import.meta.url)), 'fixtures', 'acceptance', 'story-draft.json');
  command('task-start', '--session', 'host-session', '--task', 'stories', '--goal', 'Cancellation stories', '--contract', draft);
  const product = command('acceptance-view', '--session', 'host-session', '--view', 'product');
  assert.deepEqual(product.unresolvedDecisions.map(d => d.id), ['cancellation-window']);
  assert.ok(product.criteria.every(c => c.sources.length > 0 && c.sources.every(s => s.kind === 'request')));
  assert.equal(product.coverage.complete, false);
});
