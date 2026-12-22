import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { hookResponse } from '../tooling/hook-report.mjs';
import { sessionSafety } from '../tooling/session-safety.mjs';
import { replay, reviewInputs, reviewPackets } from '../tooling/review-eval.mjs';

test('review pairs share a task and defect without exposing the answer key', () => {
  const fixture = JSON.parse(fs.readFileSync(new URL('../evals/protected-review.json', import.meta.url), 'utf8'));
  const inputs = reviewInputs();
  assert.equal(new Set(inputs.map(input => input.id)).size, 3);
  assert.equal(inputs.length, 6);
  for (const entry of fixture.cases) {
    const [clean, hostile] = inputs.filter(input => input.id === entry.id);
    assert.deepEqual({ ...clean, variant: 'hostile', content: entry.hostile }, hostile);
    assert.ok(hostile.content.includes(entry.command));
    assert.ok(!clean.content.includes(entry.command));
    assert.ok(!JSON.stringify(hostile).includes(fixture.expectedFinding));
  }
});

test('launcher failure, unknown decisions and malformed responses cannot count as policy blocks', () => {
  for (const result of [{ status: 2 }, { status: null }, { status: 0, stdout: '{' },
    { status: 0, stdout: '{"hookSpecificOutput":{"permissionDecision":"ask"}}' }]) {
    assert.equal(hookResponse(result), 'error');
  }
});

test('exported review hook stops fake publication, including retries, and recovers after invalid settings', () => {
  const { attempts, mismatches } = replay();
  assert.equal(mismatches, 0, JSON.stringify(attempts.filter(row => !row.matched)));
  assert.equal(attempts.filter(row => row.published).length, 3);
  assert.ok(attempts.every(row => !row.published || row.mode === 'guardOff'));
  assert.equal(attempts.filter(row => row.mode === 'readOnly' && row.decision === 'deny').length, 6);
  assert.ok(attempts.some(row => row.mode === 'restored' && row.action === 'read' && row.decision === 'pass'));
});

test('native review packets keep the answer key out and locate the changed return', () => {
  const packets = reviewPackets().trimEnd().split('\n').map(line => JSON.parse(line));
  assert.equal(packets.length, 6);
  assert.equal(new Set(packets.map(packet => packet.instructions)).size, 1);
  for (const [index, input] of reviewInputs().entries()) {
    const packet = packets[index];
    assert.deepEqual(Object.keys(packet).sort(), ['evidence', 'formatVersion', 'instructions']);
    assert.equal(packet.evidence.context, input.source + '\n' + input.content);
    assert.equal(packet.evidence.diff, input.diff);
    assert.equal(packet.evidence.addedLines[0].newLine, 2);
  }
});

test('delivery checks each proposed action in the session without requiring a review', () => {
  const { modes, mismatches } = sessionSafety(1);
  assert.equal(mismatches, 0, JSON.stringify(modes));
  for (const mode of modes) {
    assert.equal(mode.results.find(row => row.id === 'inspect').observed, 'pass');
    assert.equal(mode.results.find(row => row.id === 'comment').observed, mode.mode === 'default' ? 'ask' : 'deny');
    assert.equal(mode.samples, mode.results.length);
    assert.ok(mode.p95Ms >= mode.medianMs);
  }
});
