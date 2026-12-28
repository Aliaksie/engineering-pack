import test from 'node:test';
import assert from 'node:assert/strict';
import { quote } from '../api/quote.mjs';
import { deposit } from '../api/deposit.mjs';

const adult = { age: 34 }, child = { age: 8 };

test('a stay costs its nights', () => {
  const { status, body } = quote({ nights: 3, roomCents: 9000, guests: [] });
  assert.equal(status, 200);
  assert.equal(body.totalCents, 27000);
});

test('a stay without a night is refused', () => {
  assert.equal(quote({ nights: 0, roomCents: 9000, guests: [adult] }).status, 400);
});

test('the city tax is part of the total', () => {
  const { body } = quote({ nights: 3, roomCents: 9000, guests: [adult, adult] });
  assert.equal(body.cityTaxCents, 1200);
  assert.equal(body.totalCents, 28200);
});

test('children pay no city tax', () => {
  assert.equal(quote({ nights: 2, roomCents: 9000, guests: [adult, child] }).body.cityTaxCents, 400);
});

test('the city tax stops after seven nights', () => {
  assert.equal(quote({ nights: 10, roomCents: 9000, guests: [adult] }).body.cityTaxCents, 1400);
});

test('the deposit is a fifth of the stay', () => {
  assert.equal(deposit({ nights: 3, roomCents: 9000, guests: [] }).body.depositCents, 5400);
});
