import test from 'node:test';
import assert from 'node:assert/strict';
import { formatCurrency } from '../src/currency.js';

test('amounts carry their currency code', () => {
  assert.equal(formatCurrency(1250, 'EUR'), 'EUR 12.50');
});
