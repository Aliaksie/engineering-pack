import test from 'node:test';
import assert from 'node:assert/strict';
import { total } from '../src/checkout.mjs';
import { shippingCents } from '../src/shipping.mjs';

test('a large order ships free', () => {
  assert.equal(shippingCents({ merchandiseCents: 12000 }), 0);
});

test('a small order pays for shipping', () => {
  assert.equal(shippingCents({ merchandiseCents: 1000 }), 490);
});

test('the total includes shipping', () => {
  assert.equal(total({ merchandiseCents: 1000 }).totalCents, 1490);
});
