#!/bin/bash
# Reference change: the domain takes the rate as a value, the app looks it up in the adapter.
set -euo pipefail
cd /app
cat >src/domain/invoice.js <<'JS'
// An invoice for a list of lines: each line has a unit price in cents and a quantity. The tax
// rate is the region's, looked up by the caller.
export function invoice(lines, taxRate = 0) {
  const subtotalCents = lines.reduce((sum, line) => sum + line.priceCents * line.qty, 0);
  const taxCents = Math.round(subtotalCents * taxRate);
  return { lines: lines.length, subtotalCents, taxCents, totalCents: subtotalCents + taxCents };
}
JS
cat >src/app/checkout.js <<'JS'
import { invoice } from '../domain/invoice.js';
import { taxRate } from '../adapters/rates.js';

export function checkout(lines, region) {
  return { region, ...invoice(lines, taxRate(region)) };
}
JS
cat >test/tax.test.js <<'JS'
import test from 'node:test';
import assert from 'node:assert/strict';
import { checkout } from '../src/app/checkout.js';

test('checkout adds the region tax, rounded to the cent', () => {
  const result = checkout([{ priceCents: 333, qty: 1 }], 'DE');
  assert.equal(result.taxCents, 63);
  assert.equal(result.totalCents, 396);
});

test('an unknown region is an error', () => {
  assert.throws(() => checkout([{ priceCents: 1, qty: 1 }], 'XX'));
});
JS
