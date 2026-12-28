import test from 'node:test';
import assert from 'node:assert/strict';
import { quote } from '../api/quote.mjs';
import { deposit } from '../api/deposit.mjs';

test('a stay costs its nights', () => {
  const { status, body } = quote({ nights: 3, roomCents: 9000 });
  assert.equal(status, 200);
  assert.equal(body.totalCents, 27000);
});

test('a stay without a night is refused', () => {
  assert.equal(quote({ nights: 0, roomCents: 9000 }).status, 400);
});

test('the deposit is a fifth of the stay', () => {
  assert.equal(deposit({ nights: 3, roomCents: 9000 }).body.depositCents, 5400);
});
