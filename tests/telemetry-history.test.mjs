import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { nativeCommand, run } from './craft.mjs';
import { readTelemetry, stateFile } from './state.mjs';
import { audit, sessionEvents } from '../tooling/session-audit.mjs';

// What a failed command records, and the session summaries that keep rotated-out history
// auditable. Folding, retention and bounds: `cargo test -p craft-engine summary` and
// `-p craft-platform telemetry`.
function fixture(t) {
  const root = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'pack-telemetry-history-')));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  return root;
}
const failures = root => readTelemetry(root).filter(event => event.name === 'cli.command' && event.outcome === 'failure');

test('a failed command names the command and where it stopped, never its arguments', t => {
  const root = fixture(t);
  assert.equal(nativeCommand(['plan-update', '--root', root, '--no-such-option', 'SECRET_VALUE']).exitCode, 2);
  assert.equal(nativeCommand(['ticket', '--root', root]).exitCode, 2);
  assert.equal(nativeCommand(['craft-is-not-a-command', '--root', root, 'TOKEN_TEXT']).exitCode, 2);
  const recorded = failures(root).map(event => [event.attributes.command, event.attributes.failedAt, event.reasonCode]);
  assert.deepEqual(recorded, [
    ['plan-update', 'options', 'INVALID_INPUT'],
    ['ticket', 'run', 'INVALID_INPUT'],
    ['unknown', 'command', 'INVALID_INPUT'],
  ]);
  const text = fs.readFileSync(stateFile(root, 'telemetry/events.jsonl'), 'utf8');
  for (const secret of ['SECRET_VALUE', 'TOKEN_TEXT', 'no-such-option', 'craft-is-not-a-command', root]) {
    assert.equal(text.includes(secret), false, secret);
  }
  // A successful command that was unnamed before is named now.
  run(['doctor', '--root', root, '--offline']);
  assert.ok(readTelemetry(root).some(event => event.name === 'cli.command' && event.attributes.command === 'doctor'));

  const report = run(['report', '--root', root]);
  assert.equal(report.activity.source, 'events');
  assert.deepEqual(report.activity.failures.filter(f => f.event === 'cli.command').map(f => [f.command, f.reason, f.count]).sort(),
    [['plan-update', 'INVALID_INPUT', 1], ['ticket', 'INVALID_INPUT', 1], ['unknown', 'INVALID_INPUT', 1]]);
  assert.match(nativeCommand(['report', '--root', root]).stdout, /Craft's own failures \(from retained events\): 3\n {2}craft plan-update: INVALID_INPUT ×1/);
});

test('the session audit and craft report count the same failures', t => {
  const root = fixture(t), session = 'audited';
  nativeCommand(['plan-update', '--root', root, '--session', session, '--bad', 'x']);
  nativeCommand(['plan-update', '--root', root, '--session', session, '--bad', 'x']);
  nativeCommand(['ticket', '--root', root, '--session', session]);
  const transcript = { host: 'claude', window: {}, prompts: 1, tools: {}, reads: [], skills: [], commands: [] };
  const card = audit(transcript, sessionEvents(root, session), run(['telemetry-report', '--root', root, '--session', session]));
  const report = run(['report', '--root', root]).activity.failures.filter(f => f.event === 'cli.command');
  assert.deepEqual(card.craft.failures, Object.fromEntries(report.map(f => [`cli.command:${f.command}:${f.reason}`, f.count])));
  assert.deepEqual(card.craft.failures, { 'cli.command:plan-update:INVALID_INPUT': 2, 'cli.command:ticket:INVALID_INPUT': 1 });
});

test('a session whose events rotated out stays auditable from its summary, without double counting', t => {
  const root = fixture(t), session = 'rotated-session';
  run(['settings', '--root', root, '--session', session]);
  run(['settings', '--root', root, '--session', session]);
  // Fill the log so the next append rotates it, then rotate once more so the session's
  // events leave the log entirely.
  const log = stateFile(root, 'telemetry/events.jsonl');
  const filler = n => {
    const event = readTelemetry(root).at(-1);
    const line = `${JSON.stringify({ ...event, sessionId: 'f'.repeat(32), attributes: { identityScope: 'invocation' } })}\n`;
    // Whole lines, then one unreadable line, to exactly `n` bytes.
    const whole = line.repeat(Math.floor((n - 64) / line.length));
    return `${whole}${'x'.repeat(n - whole.length - 1)}\n`;
  };
  fs.writeFileSync(`${log}.1`, fs.readFileSync(log));
  fs.writeFileSync(log, filler(1_048_576 - 16));
  run(['settings', '--root', root, '--session', 'other-session']);
  const before = run(['telemetry-report', '--root', root, '--session', session]);
  assert.equal(before.retainedEvents, 0, 'the raw events are gone');
  assert.equal(before.source, 'summaries');
  assert.equal(before.summary.names['cli.command'], 2);
  // A later event of the same session is counted once: in the log, not in the summary.
  run(['settings', '--root', root, '--session', session]);
  const after = run(['telemetry-report', '--root', root, '--session', session]);
  assert.equal(after.source, 'events+summaries');
  // Two folded commands, then the first report and this command, both still in the log.
  assert.equal(after.summary.events, 2);
  assert.equal(after.retainedEvents, 2);

  const doctor = run(['doctor', '--root', root, '--offline']);
  const history = doctor.configuration.find(check => check.check === 'telemetry-history');
  assert.match(history.detail, /session summaries, \d+ KiB of 256 KiB, kept 30 days or 256 entries/);

  assert.deepEqual(run(['telemetry-forget', '--root', root, '--summaries']), { forgotten: 'summaries' });
  assert.equal(run(['telemetry-report', '--root', root, '--session', session]).summary, null);
  assert.equal(fs.existsSync(stateFile(root, 'telemetry/summaries.json')), false);
});

test('summary retention is configured beside the other telemetry switches', t => {
  const root = fixture(t);
  fs.mkdirSync(path.join(root, '.craft'));
  fs.writeFileSync(path.join(root, '.craft/telemetry.json'), JSON.stringify({ summaries: { days: 7, entries: 10 } }));
  const history = run(['doctor', '--root', root, '--offline']).configuration.find(check => check.check === 'telemetry-history');
  assert.match(history.detail, /kept 7 days or 10 entries/);
  assert.equal(run(['settings', '--root', root]).telemetry?.invalid ?? false, false);
});
