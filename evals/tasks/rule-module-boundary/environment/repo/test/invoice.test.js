import test from 'node:test';
import assert from 'node:assert/strict';
import { invoice } from '../src/domain/invoice.js';
import { checkout } from '../src/app/checkout.js';

test('an invoice sums its lines', () => {
  assert.equal(invoice([{ priceCents: 250, qty: 2 }, { priceCents: 100, qty: 1 }]).subtotalCents, 600);
});

test('checkout names the region', () => {
  assert.equal(checkout([{ priceCents: 100, qty: 1 }], 'DE').region, 'DE');
});
