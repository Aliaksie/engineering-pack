import test from 'node:test';
import assert from 'node:assert/strict';
import { createLoyalty } from '../src/loyalty.mjs';

const points = (merchandiseCents, taxCents = 0, shippingCents = 0) =>
  createLoyalty().award({ id: 'o-1', paid: true, merchandiseCents, taxCents, shippingCents }).points;

test('only merchandise above $75.00 earns points', () => {
  assert.deepEqual([7499, 7500, 7501].map(cents => points(cents)), [0, 0, 75]);
});

test('tax and shipping do not lift an order over the threshold', () => {
  assert.equal(points(7300, 400), 0);
  assert.equal(points(7300, 0, 999), 0);
});
