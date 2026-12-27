import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { launch, run } from './craft.mjs';
import { readSessionState, activeTask, bindingFile, holdLock } from './session-state.mjs';
import { contractDigest as engineeringContractDigest } from './acceptance-view.mjs';
import { deliverHook, observeTests } from './native-hook.mjs';
import { updateSessionState } from './session-state.mjs';
import { readCheckpoint, recoverCheckpoint } from './checkpoint-cli.mjs';
import { readTelemetry } from './state.mjs';

// One native delivery hook event; the structured decision, before host serialization.
const deliver = (cwd, lifecycle, { session = 'host-session', ...options } = {}) => deliverHook(cwd, lifecycle, { session, ...options });

function fixture(t) {
  const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-task-lifecycle-')));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const git = (...args) => {
    const result = spawnSync('git', ['-C', root, '-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false', '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.test', ...args], { encoding: 'utf8' });
    assert.equal(result.status, 0, result.stderr); return result.stdout.trim();
  };
  git('init', '-q');
  fs.writeFileSync(path.join(root, 'value.mjs'), 'export const SymbolValue = 1;\n');
  git('add', '.'); git('commit', '-qm', 'fixture');
  const command = (name, ...args) => run([name, '--root', root, '--session', 'host-session', ...args]);
  const start = (task = 'fix-value', goal = 'Fix the value') => command('task-start', '--task', task, '--goal', goal, '--file', 'value.mjs');
  const step = (extra = []) => command('task-step', '--stage', 'implement', '--target', 'acceptance:value', '--approach', 'bounded-fix', '--evidence', 'checks/value-1', '--outcome', 'passed', '--result', 'Value corrected', '--next', 'Verify the value', ...extra);
  return { root, git, command, start, step };
}

test('ordinary lifecycle binds discovery, records semantic acceptance, saves continuation and returns advice', t => {
  const { root, git, command, start, step } = fixture(t);
  const begun = start();
  assert.equal(begun.routing.intent, 'implement');
  assert.equal(activeTask(root, 'host-session'), 'fix-value');
  const first = command('locate', '--term', 'SymbolValue');
  assert.equal(first.discovery.fresh, 1);
  assert.equal(command('locate', '--term', 'SymbolValue').discovery.reused, 1);
  const accepted = step();
  assert.equal(accepted.recorded.outcome, 'passed');
  assert.equal(accepted.status.task.stage, 'implement');
  assert.equal(accepted.nextStep.action, 'design-verification');
  const saved = readCheckpoint(root, 'host-session');
  assert.equal(saved.taskId, 'fix-value');
  assert.equal(saved.continuation.currentState, 'Value corrected');
  assert.equal(saved.continuation.nextStep, 'Verify the value');
  assert.equal(accepted.status.usage.status, 'unknown');
  assert.equal(command('session').suppressed, true);
  assert.equal(readSessionState(root, 'host-session', 'fix-value').attempts.length, 1);
  assert.equal(fs.existsSync(path.join(root, '.craft', 'state')), true);
  assert.equal(fs.existsSync(path.join(root, '.craft', 'project.json')), false);
  assert.equal(git('status', '--porcelain'), '', 'the records hide themselves from Git');
});

test('declared task risks select the route capability and persist across task-start', t => {
  const { command } = fixture(t);
  const begun = command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--file', 'value.mjs', '--risk', 'security-sensitive');
  assert.equal(begun.routing.capability.class, 'strong');
  const repeated = command('task-start', '--task', 'fix-value', '--goal', 'Fix the value');
  assert.equal(repeated.routing.capability.class, 'strong');
});

test('task files are saved in their project-relative form, so a respelling is the same scope', t => {
  const { root, command } = fixture(t);
  command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--stage', 'verify', '--file', './value.mjs');
  assert.deepEqual(readSessionState(root, 'host-session', 'fix-value').taskRecord.files, ['value.mjs']);
  command('task-step', '--stage', 'verify', '--target', 'acceptance:value', '--approach', 'manual-check', '--evidence', 'checks/value', '--outcome', 'passed', '--result', 'Acceptance checked', '--next', 'Return the result', '--complete');
  command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--stage', 'verify', '--file', 'value.mjs');
  assert.equal(readSessionState(root, 'host-session', 'fix-value').taskRecord.goalComplete, true);
});

test('source edits invalidate stored acceptance and native tool success never creates a receipt', t => {
  const { root, command, start } = fixture(t);
  start();
  const verified = command('task-step', '--stage', 'verify', '--target', 'acceptance:value', '--approach', 'manual-check', '--evidence', 'checks/value', '--outcome', 'passed', '--result', 'Acceptance checked', '--next', 'Return the result', '--complete');
  assert.equal(verified.complete, true);
  assert.equal(verified.status.task.goalComplete, true);
  fs.appendFileSync(path.join(root, 'value.mjs'), '// new source\n');
  const status = command('session');
  assert.equal(status.taskEvidenceStale, true);
  assert.equal(status.task.goalComplete, false);
  assert.equal(status.task.verification, 'unknown');
  const delivered = deliver(root, 'before-tool', { tool: 'edit', file: path.join(root, 'value.mjs') });
  assert.equal(delivered.context.data.taskIdentity.task, 'fix-value');
  assert.equal(readSessionState(root, 'host-session', 'fix-value').attempts.length, 1);
});

test('a blocked verify step records no verification result', t => {
  const { root, command, start } = fixture(t);
  start();
  const verify = outcome => command('task-step', '--stage', 'verify', '--target', 'acceptance:value', '--approach', 'manual-check', '--evidence', 'checks/value', '--outcome', outcome, '--result', 'Checked', '--next', 'Retry');
  verify('passed');
  for (const outcome of ['permission-denied', 'tool-unavailable', 'blocked']) {
    verify(outcome);
    const record = readSessionState(root, 'host-session', 'fix-value').taskRecord;
    assert.deepEqual([record.status, record.verification, record.verificationRevision], ['blocked', undefined, undefined], outcome);
  }
  verify('quality-failure');
  assert.equal(readSessionState(root, 'host-session', 'fix-value').taskRecord.verification, 'failed');
});

test('session declarations fill only fields a saved task record does not own', t => {
  const { root, command, start, step } = fixture(t);
  start(); step();
  fs.appendFileSync(path.join(root, 'value.mjs'), '// new source\n');
  const data = path.join(root, 'declared.json');
  fs.writeFileSync(data, JSON.stringify({ task: { status: 'completed', goalComplete: true, verification: 'passed', safeBoundary: true, stage: 'plan', almostComplete: true } }));
  const status = command('session', '--data', data);
  assert.equal(status.taskEvidenceStale, true);
  assert.deepEqual([status.task.status, status.task.goalComplete, status.task.verification, status.task.safeBoundary, status.task.stage],
    ['working', false, 'unknown', false, 'implement']);
  assert.equal(status.task.almostComplete, true);
  assert.notEqual(status.recommendation?.action, 'summarize-evidence');
});

test('task-step accounts separately installed guidance with verified bundle roots', t => {
  const { command, start } = fixture(t); start();
  const delivery = path.resolve('dist/codex/packages/craft-delivery');
  const engineering = path.resolve('dist/codex/packages/craft-engineering');
  const result = command('task-step', '--stage', 'verify', '--target', 'acceptance:value',
    '--approach', 'manual-check', '--evidence', 'checks/value', '--outcome', 'passed',
    '--result', 'Acceptance checked', '--next', 'Return evidence', '--complete',
    '--bundle', delivery, '--bundle', engineering);
  assert.equal(result.status.packReport.complete, true);
  assert.ok(result.status.packReport.totals.bytes > 0);
  assert.equal(command('session', '--bundle', delivery, '--bundle', engineering).packReport.complete, true);
});

test('task transitions isolate attempts and reuse, clear continuation, and preserve the previous task', t => {
  const { root, command, start, step } = fixture(t);
  start(); step(); command('locate', '--term', 'SymbolValue');
  start('next-task', 'Implement a different outcome');
  assert.equal(command('locate', '--term', 'SymbolValue').discovery.reused, 0);
  assert.equal(readSessionState(root, 'host-session', 'next-task').attempts.length, 0);
  assert.equal(readSessionState(root, 'host-session', 'fix-value').attempts.length, 1);
  assert.equal(readCheckpoint(root, 'host-session').taskId, 'next-task');
  assert.equal(readCheckpoint(root, 'host-session').continuation, undefined);
  assert.throws(() => start('fix-value', 'A different goal with the old id'), /different goal/);
  assert.equal(activeTask(root, 'host-session'), 'next-task');
});

test('unrelated acceptance success cannot erase a failure or complete the task', t => {
  const { root, command, start } = fixture(t); start();
  const receipt = (target, outcome, extra = []) => command('task-step', '--target', target, '--approach', 'bounded-check', '--evidence', `checks/${target}`, '--outcome', outcome, '--result', 'Observed check outcome', '--next', 'Resolve remaining acceptance', ...extra);
  receipt('acceptance:primary', 'quality-failure');
  receipt('acceptance:secondary', 'passed');
  assert.equal(command('session').activity.attempts, 1);
  assert.throws(() => receipt('acceptance:secondary', 'passed', ['--complete']), /unresolved acceptance/);
  assert.equal(readSessionState(root, 'host-session', 'fix-value').attempts.length, 2);
  assert.equal(receipt('acceptance:primary', 'passed', ['--complete']).complete, true);
});

test('prerequisite resolution clears only matching blockers without certifying acceptance or clearing quality failures', t => {
  const { root, command, start } = fixture(t); start();
  const receipt = (target, outcome, extra = []) => command('task-step', '--stage', 'verify', '--target', target,
    '--approach', 'bounded-check', '--evidence', 'checks/prerequisite', '--outcome', outcome,
    '--result', 'Observed prerequisite state', '--next', 'Continue acceptance', ...extra);
  receipt('acceptance:scope', 'quality-failure');
  receipt('acceptance:scope', 'tool-unavailable');
  receipt('acceptance:other', 'blocked');
  assert.throws(() => receipt('acceptance:missing', 'prerequisite-resolved'), /matching unresolved blocker/);
  assert.throws(() => receipt('acceptance:scope', 'prerequisite-resolved', ['--complete']), /passed acceptance/);
  const resolved = receipt('acceptance:scope', 'prerequisite-resolved', ['--profile', 'standard', '--host', 'codex']);
  assert.equal(resolved.complete, false);
  assert.equal(resolved.status.task.verification, undefined);
  assert.throws(() => receipt('acceptance:scope', 'prerequisite-resolved'), /matching unresolved blocker/);
  assert.throws(() => receipt('acceptance:scope', 'passed', ['--complete']), /unresolved/);
  receipt('acceptance:other', 'prerequisite-resolved');
  const accepted = receipt('acceptance:scope', 'passed', ['--complete']);
  assert.equal(accepted.complete, true);
});

test('missing or corrupt identity stays limited; disabled snapshots do not disable task receipts', t => {
  const { root, command, start, step } = fixture(t);
  assert.throws(() => step(), /task-start binding/);
  assert.throws(() => run(['task-start', '--root', root, '--task', 't', '--goal', 'Outcome']), /session/);
  assert.equal(command('locate', '--term', 'SymbolValue').reuse.enabled, false);
  const preferences = path.join(root, '.git', 'test-preferences.json');
  fs.writeFileSync(preferences, '{"checkpoint":{"enabled":false}}', { mode: 0o600 });
  const begun = command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--preferences', preferences);
  assert.equal(begun.checkpoint.status, 'disabled');
  const accepted = step(['--preferences', preferences]);
  assert.equal(accepted.checkpoint.status, 'disabled');
  assert.equal(readCheckpoint(root, 'host-session'), null);
  fs.writeFileSync(bindingFile(root, 'host-session'), '{malformed');
  assert.equal(command('locate', '--term', 'SymbolValue').reuse.enabled, false);
  assert.throws(() => step(), /JSON|property|position|line \d+ column/i);
  assert.equal(readSessionState(root, 'host-session', 'fix-value').attempts.length, 1);
});

test('stale explicit task assignments and busy session bindings cannot record a step', t => {
  const { root, command, start, step } = fixture(t);
  start(); start('another-task', 'Different task');
  assert.throws(() => step(['--task', 'fix-value']), /active task binding/);
  assert.equal(readSessionState(root, 'host-session', 'fix-value').attempts.length, 0);
  const lock = `${bindingFile(root, 'host-session')}.lock`;
  fs.writeFileSync(lock, 'another task writer');
  assert.throws(() => step(), /writer is busy/);
  assert.equal(readSessionState(root, 'host-session', 'another-task').attempts.length, 0);
  assert.equal(fs.readFileSync(lock, 'utf8'), 'another task writer');
});

test('an exported package launcher retains a binding across independent processes', t => {
  const { root } = fixture(t);
  const pkg = path.resolve('dist/codex/packages/craft-delivery');
  const invoke = (action, ...args) => {
    const result = launch(pkg, [action, '--root', root, '--session', 'export-session', ...args, ...(args.includes('--json') ? [] : ['--json'])]);
    assert.equal(result.status, 0, result.stderr); return JSON.parse(result.stdout);
  };
  invoke('task-start', '--task', 'export-task', '--goal', 'Correct the exported fixture', '--file', 'value.mjs');
  invoke('locate', '--term', 'SymbolValue');
  assert.equal(invoke('locate', '--term', 'SymbolValue').discovery.reused, 1);
  const accepted = invoke('task-step', '--target', 'acceptance:export', '--approach', 'bounded-check', '--evidence', 'checks/export', '--outcome', 'passed', '--result', 'Exported CLI accepted the step', '--next', 'Verify the fixture');
  assert.equal(accepted.task, 'export-task');
  assert.equal(accepted.checkpoint.state.continuation.currentState, 'Exported CLI accepted the step');
  const resumed = invoke('session', '--json');
  assert.equal(resumed.task.id, 'export-task');
  assert.equal(resumed.checkpoint.status, 'fresh');
});

// The accepted-source guard on the continuation is covered in application/src/checkpoint.rs.

test('explicit task data and notice inputs take precedence over the session binding', t => {
  const { root, command, start, step } = fixture(t);
  start(); step();
  const data = path.join(root, '.git', 'explicit-task.json');
  fs.writeFileSync(data, JSON.stringify({ previous: { key: 'caller-notice', at: new Date().toISOString() } }));
  assert.equal(command('session', '--data', data).suppressed, false);
  start('another-task', 'Different task');
  fs.writeFileSync(data, JSON.stringify({ task: { id: 'fix-value' } }));
  assert.equal(command('session', '--data', data).task.id, 'fix-value');
  assert.equal(activeTask(root, 'host-session'), 'another-task');
  fs.writeFileSync(data, JSON.stringify({ taskId: 'fix-value' }));
  assert.equal(command('checkpoint-save', '--data', data).state.taskId, 'fix-value');
  assert.equal(activeTask(root, 'host-session'), 'another-task');
});

test('scope and risk changes invalidate completed acceptance and continuation without source edits', t => {
  const { root, command, start } = fixture(t); start();
  command('task-step', '--stage', 'verify', '--target', 'acceptance:value', '--approach', 'manual-check', '--evidence', 'checks/value', '--outcome', 'passed', '--result', 'Acceptance checked', '--next', 'Return the result', '--complete');
  assert.equal(command('session').checkpoint.status, 'fresh');
  command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--stage', 'verify', '--file', 'value.mjs', '--file', 'another.mjs', '--risk', 'security');
  const status = command('session');
  assert.equal(status.task.goalComplete, false);
  assert.notEqual(status.task.verification, 'passed');
  assert.equal(status.taskEvidenceStale, true);
  assert.equal(status.checkpoint.status, 'stale-or-incomplete');
  assert.equal(readCheckpoint(root, 'host-session').continuation.currentState, 'Acceptance checked');
});

test('a stale checkpoint is a recorded session state, not a failure', t => {
  const { root, command, start } = fixture(t); start();
  command('task-step', '--stage', 'verify', '--target', 'acceptance:value', '--approach', 'manual-check', '--evidence', 'checks/value', '--outcome', 'passed', '--result', 'Acceptance checked', '--next', 'Return the result', '--complete');
  command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--stage', 'verify', '--file', 'value.mjs', '--risk', 'security');
  const before = readTelemetry(root).length;
  assert.equal(command('session').checkpoint.status, 'stale-or-incomplete');
  const events = readTelemetry(root).slice(before);
  assert.equal(events.find(event => event.name === 'session.observed').attributes.reason, 'stale');
  assert.deepEqual(events.filter(event => event.outcome === 'failure').map(event => event.reasonCode), []);
});

test('same-SHA branch and detached transitions require rebinding and new acceptance', t => {
  const { root, git, command, start } = fixture(t); start();
  const complete = () => command('task-step', '--stage', 'verify', '--target', 'acceptance:value', '--approach', 'manual-check', '--evidence', 'checks/value', '--outcome', 'passed', '--result', 'Acceptance checked', '--next', 'Return the result', '--complete');
  complete();
  const original = git('rev-parse', 'HEAD');
  for (const transition of [['switch', '-c', 'consumer-trunk'], ['switch', '--detach', original]]) {
    git(...transition);
    assert.equal(git('rev-parse', 'HEAD'), original);
    assert.equal(activeTask(root, 'host-session'), undefined);
    assert.throws(() => complete(), /task-start binding/);
    const stale = command('session', '--task', 'fix-value');
    assert.equal(stale.task.goalComplete, false);
    assert.equal(stale.checkpoint.status, 'stale-or-incomplete');
    command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--stage', 'verify');
    assert.equal(activeTask(root, 'host-session'), 'fix-value');
    assert.equal(command('session').task.goalComplete, false);
    assert.equal(complete().status.checkpoint.status, 'fresh');
  }
});


test('risk-only changes invalidate verification and continuation for unchanged files', t => {
  const { command, start } = fixture(t); start();
  command('task-step', '--stage', 'verify', '--target', 'acceptance:value', '--approach', 'manual-check', '--evidence', 'checks/value', '--outcome', 'passed', '--result', 'Acceptance checked', '--next', 'Return the result', '--complete');
  command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--stage', 'verify', '--file', 'value.mjs', '--risk', 'security');
  const status = command('session');
  assert.equal(status.task.goalComplete, false);
  assert.notEqual(status.task.verification, 'passed');
  assert.equal(status.checkpoint.status, 'stale-or-incomplete');
});

function structuredFixture(t) {
  const f = fixture(t);
  const contract = JSON.parse(fs.readFileSync(new URL('./fixtures/acceptance/contract.json', import.meta.url), 'utf8').replaceAll('"src"', '"value.mjs"'));
  const contractFile = path.join(f.root, '.git', 'acceptance-contract.json');
  const evidenceFile = path.join(f.root, '.git', 'acceptance-evidence.json');
  fs.writeFileSync(contractFile, JSON.stringify(contract));
  const start = () => f.command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--file', 'value.mjs', '--contract', contractFile);
  const submit = (records, extra = [], expected = f.command('session')) => {
    fs.writeFileSync(evidenceFile, JSON.stringify({ formatVersion: 2, records }));
    return f.command('task-step', '--stage', 'verify', '--target', 'acceptance:value', '--approach', 'criterion-checks',
      '--evidence', 'retained/checks', '--outcome', 'passed', '--result', 'Criteria assessed', '--next', 'Report remaining gaps',
      '--acceptance-evidence', evidenceFile, '--expected-task-contract', expected.taskContract,
      '--expected-evidence-digest', expected.evidenceDigest, ...extra);
  };
  // Each record takes the run the host reported on the tree as it is now.
  const records = (binding = f.command('session').binding) => {
    observeTests(f.root, 'host-session');
    return contract.criteria.map(criterion => ({
      id: `check-${criterion.id}`, criterionIds: [criterion.id], scope: criterion.scope,
      contract: engineeringContractDigest(contract), binding, checkId: 'value-check', kind: 'check',
      artifact: 'retained/checks', observedAt: '2026-10-22T00:00:00Z', reporter: 'fixture assessor',
      basis: criterion.description, support: 'verified', execution: 'passed', tests: 'observed'
    }));
  };
  return { ...f, contract, contractFile, start, submit, records };
}

test('structured CLI completion survives restart, attempt eviction and checkpoint recovery', t => {
  const { root, command, start, submit, records } = structuredFixture(t);
  const begun = start();
  assert.equal(begun.acceptance.complete, false);
  assert.equal(begun.acceptance.assurance, 'attributed');
  assert.throws(() => submit(records().slice(0, 1), ['--complete']), /every required criterion/);
  assert.equal(readSessionState(root, 'host-session', 'fix-value').attempts.length, 0);
  assert.equal(submit(records(), ['--complete']).complete, true);
  for (let i = 0; i < 26; i++) command('session-attempt', '--data', writeAttempt(root, i));
  const saved = readSessionState(root, 'host-session', 'fix-value');
  assert.equal(saved.formatVersion, 2);
  assert.equal(saved.attempts.length, 24);
  assert.equal(saved.taskRecord.acceptanceEvidence.records.length, 2);
  const restarted = spawnSync(process.env.CRAFT_NATIVE_BINARY, ['session', '--root', root, '--session', 'host-session', '--bundle', path.resolve('.'), '--json'], { encoding: 'utf8' });
  assert.equal(restarted.status, 0, restarted.stderr);
  const status = JSON.parse(restarted.stdout);
  assert.equal(status.acceptance.complete, true);
  assert.equal(status.task.goalComplete, true);
  assert.equal(status.checkpoint.status, 'fresh');
  assert.equal(readCheckpoint(root, 'host-session').continuationSource.taskContract, status.taskContract);
});

test('compaction recovery reloads current criterion gaps without renewing evidence', t => {
  const { root, start, submit, records, contract, contractFile } = structuredFixture(t);
  start();
  submit(records().slice(0, 1));
  // After compaction the model gets the task's resume, with acceptance as current source sees it.
  const recover = () => {
    const context = deliver(root, 'after-compact', { host: 'claude' }).context;
    assert.match(context.text, /^Craft task records to resume from/);
    return context.data;
  };
  const pending = recover();
  assert.equal(pending.task, 'fix-value');
  assert.equal(pending.acceptance.complete, false);
  assert.ok(pending.acceptance.gap.length > 0);
  submit(records(), ['--complete']);
  const complete = recover();
  assert.equal(complete.status, 'completed');
  assert.equal(complete.acceptance.complete, true);
  fs.appendFileSync(path.join(root, 'value.mjs'), '// changed after checks\n');
  const stale = recover();
  assert.equal(stale.status, 'working');
  assert.equal(stale.acceptance.complete, false);
  assert.ok(stale.acceptance.staleEvidence > 0);
  assert.match(stale.source, /recheck/);
  contract.criteria[0].description = 'Revised criterion';
  fs.writeFileSync(contractFile, JSON.stringify(contract));
  start();
  assert.equal(recover().acceptance.staleEvidence, undefined);
});

test('checkpoint recovery keeps switched and unreadable tasks separate from historical acceptance', t => {
  const { root, start, submit, records, command } = structuredFixture(t);
  start(); submit(records(), ['--complete']);
  const preferences = path.join(root, '.git', 'no-checkpoint.json');
  fs.writeFileSync(preferences, '{"checkpoint":{"enabled":false}}');
  command('task-start', '--task', 'another-task', '--goal', 'Another task', '--preferences', preferences);
  const switched = recoverCheckpoint(root, 'host-session');
  assert.equal(switched.saved.taskId, 'fix-value');
  assert.equal(switched.taskRecovery.task.id, 'another-task');
  assert.equal(switched.taskRecovery.checkpointTaskMatches, false);
  fs.writeFileSync(bindingFile(root, 'host-session'), '{broken');
  const unavailable = recoverCheckpoint(root, 'host-session');
  assert.deepEqual(unavailable.taskRecovery, { status: 'unavailable' });
  assert.equal(unavailable.saved.taskId, 'fix-value');
});

test('criterion recovery stays functional without telemetry and keeps prose out of events', t => {
  const { root, contract, contractFile, start, submit, records } = structuredFixture(t);
  const privateText = 'PRIVATE-criterion-source-material-7321';
  contract.criteria[0].description = privateText;
  fs.writeFileSync(contractFile, JSON.stringify(contract));
  start(); submit(records().slice(0, 1));
  const recovery = recoverCheckpoint(root, 'host-session');
  assert.equal(recovery.taskRecovery.acceptance.complete, false);
  const before = readTelemetry(root);
  assert.ok(before.some(event => event.name === 'checkpoint.recovered'));
  assert.equal(JSON.stringify(before).includes(privateText), false);
  fs.writeFileSync(path.join(root, '.craft', 'telemetry.json'), '{"local":false}');
  // The new settings file changes the source snapshot; verify again rather than
  // expecting evidence from before that change to remain current.
  assert.equal(submit(records(), ['--complete']).complete, true);
  assert.equal(recoverCheckpoint(root, 'host-session').taskRecovery.acceptance.complete, true);
  assert.deepEqual(readTelemetry(root), before);
});

function writeAttempt(root, i) {
  const file = path.join(root, '.git', 'attempt.json');
  fs.writeFileSync(file, JSON.stringify({ operation: 'verify', target: `closed-${i}`, approach: 'fixture', evidence: 'retained/checks', outcome: 'passed' }));
  return file;
}

test('structured evidence reports missing, failed, unavailable, irrelevant and optional coverage', t => {
  const { root, contract, contractFile, command, start, submit, records } = structuredFixture(t);
  start();
  // The failure comes last: a ledger that holds one on this source cannot be replaced without it.
  for (const change of [r => { r[1].execution = 'not-run'; }, r => { r[1].execution = 'not-available'; },
    r => { r[1].checkId = 'unrelated'; }, r => { r[1].binding.identity = null; }, () => {}, r => { r[1].execution = 'failed'; }]) {
    const evidence = records(); delete evidence[1].tests; change(evidence);
    const observed = submit(evidence);
    assert.equal(observed.acceptance.complete, false);
    assert.throws(() => submit(evidence, ['--complete']), /every required criterion/);
  }
  contract.criteria[1].required = false;
  fs.writeFileSync(contractFile, JSON.stringify(contract)); start();
  const complete = submit(records().slice(0, 1), ['--complete']);
  assert.equal(complete.complete, true);
  assert.equal(complete.acceptance.criteria[1].status, 'gap');
  assert.equal(complete.acceptance.assurance, 'attributed');
  assert.equal(command('session').acceptance.criteria[0].status, 'verified');
  assert.equal(readSessionState(root, 'host-session', 'fix-value').taskRecord.acceptanceEvidence.records.length, 1);
});

test('source changes, contract edits and delayed ledger writers cannot certify current completion', t => {
  const { root, contract, contractFile, command, start, submit, records } = structuredFixture(t);
  start();
  const old = records();
  submit(old);
  const delayed = command('session');
  const newer = records(); newer[0].basis = 'Updated assessment basis';
  submit(newer);
  assert.throws(() => submit(old, [], delayed), /ledger changed/);
  fs.appendFileSync(path.join(root, 'value.mjs'), '// changed after checks\n');
  assert.equal(command('session').acceptance.records[0].freshness, 'stale');
  assert.throws(() => submit(old, ['--complete']), /no test run observed on the current tree/);
  submit(records(), ['--complete']);
  contract.criteria[0].description = 'Amended acceptance without source changes';
  fs.writeFileSync(contractFile, JSON.stringify(contract));
  const before = command('session'); start();
  assert.equal(command('session').task.goalComplete, false);
  assert.equal(command('session').acceptance.records.length, 0);
  assert.throws(() => submit(old, [], before), /task contract changed/);
  const scopeBefore = command('session');
  command('task-start', '--task', 'fix-value', '--goal', 'Fix the value', '--risk', 'new risk');
  assert.throws(() => submit(records(), [], scopeBefore), /task contract changed/);
});

test('structured state refuses busy writers and combined capacity overflow without losing prior evidence', t => {
  const { root, command, start, submit, records } = structuredFixture(t);
  start(); submit(records());
  const before = readSessionState(root, 'host-session', 'fix-value');
  const release = holdLock(bindingFile(root, 'host-session'));
  try { assert.throws(() => submit(records()), /writer is busy/); }
  finally { release(); }
  assert.deepEqual(readSessionState(root, 'host-session', 'fix-value'), before);
  updateSessionState(root, 'host-session', 'fix-value', state => { state.padding = 'x'.repeat(121000); });
  const padded = readSessionState(root, 'host-session', 'fix-value');
  const large = records();
  for (let i = 0; i < 10; i++) large.push({ ...large[0], id: `extra-${i}`, basis: 'b'.repeat(512), artifact: 'a'.repeat(1024) });
  assert.throws(() => submit(large), /limit|large|capacity|bound|size/);
  assert.deepEqual(readSessionState(root, 'host-session', 'fix-value'), padded);
  assert.equal(command('session').acceptance.complete, true);
});
