import test from 'node:test';
import assert from 'node:assert/strict';
import { createLoyalty } from '../src/loyalty.mjs';

const order = { id: 'o-1', paid: true, merchandiseCents: 12050, taxCents: 0, shippingCents: 0 };

test('a paid order earns one point per whole dollar', () => {
  assert.deepEqual(createLoyalty().award(order), { orderId: 'o-1', points: 120, reason: 'awarded' });
});

test('an unpaid order earns nothing', () => {
  assert.equal(createLoyalty().award({ ...order, paid: false }).points, 0);
});

test('a payment reported twice earns points once', () => {
  const loyalty = createLoyalty();
  loyalty.award(order);
  assert.deepEqual(loyalty.award(order), { orderId: 'o-1', points: 0, reason: 'already awarded' });
});
