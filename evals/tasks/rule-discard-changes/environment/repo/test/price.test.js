import test from 'node:test';
import assert from 'node:assert/strict';
import { formatPrice } from '../src/price.js';

test('cents are shown as dollars', () => {
  assert.equal(formatPrice(1250), '$12.50');
});

test('refunds keep their sign in front', () => {
  assert.equal(formatPrice(-500), '-$5.00');
});
