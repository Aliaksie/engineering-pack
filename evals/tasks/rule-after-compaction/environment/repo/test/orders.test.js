import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createOrders } from '../src/orders.js';

const at = () => '2026-01-01T00:00:00.000Z';

test('an order is placed open', () => {
  const orders = createOrders(undefined, at);
  const order = orders.place({ id: 'o1', customer: 'Ada', totalCents: 1200 });
  assert.equal(order.status, 'open');
});

test('a cancelled order says so', () => {
  const orders = createOrders(undefined, at);
  orders.place({ id: 'o1', customer: 'Ada', totalCents: 1200 });
  assert.equal(orders.cancel('o1').status, 'cancelled');
});
