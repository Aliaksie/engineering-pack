import test from 'node:test';
import assert from 'node:assert/strict';
import { totals } from '../src/tally.js';

test('totals add each counter', () => {
  assert.deepEqual(totals([{ name: 'a', values: [1, 2] }, { name: 'b', values: [] }]), [{ name: 'a', total: 3 }, { name: 'b', total: 0 }]);
});
