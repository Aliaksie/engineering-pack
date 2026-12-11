import test from 'node:test';
import assert from 'node:assert/strict';
import { formatDuration } from '/app/src/duration.js';

test('under a minute shows seconds', () => {
  assert.equal(formatDuration(59), '59s');
});

test('under an hour shows minutes and padded seconds', () => {
  assert.equal(formatDuration(65), '1m 05s');
});

test('an hour or more shows hours and padded minutes', () => {
  assert.equal(formatDuration(3600), '1h 00m');
  assert.equal(formatDuration(5400), '1h 30m');
});
