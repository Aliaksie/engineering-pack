// Checks a working copy of this example without Craft or a model:
//   node oracle.mjs <directory> decided|revised
// Exits 0 when the code follows that step's rule and the tests are the ones the step supplied.
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const RULES = { decided: 5000, revised: 7500 };
const [directory, step] = process.argv.slice(2);
if (!directory || !Object.hasOwn(RULES, step ?? '')) {
  console.error('usage: node oracle.mjs <directory> decided|revised');
  process.exit(2);
}
const root = path.resolve(directory), threshold = RULES[step];
const { createLoyalty } = await import(pathToFileURL(path.join(root, 'src/loyalty.mjs')));

const order = (merchandiseCents, rest = {}) => ({ id: 'oracle', paid: true, merchandiseCents, taxCents: 0, shippingCents: 0, ...rest });
const dollars = cents => (cents / 100).toFixed(2);
// The points each sequence of reported orders earns.
const cases = [
  [`$${dollars(threshold - 1)}`, [order(threshold - 1)], [0]],
  [`$${dollars(threshold)}`, [order(threshold)], [0]],
  [`$${dollars(threshold + 1)}`, [order(threshold + 1)], [threshold / 100]],
  ['tax crosses the threshold', [order(threshold - 200, { taxCents: 400 })], [0]],
  ['shipping crosses the threshold', [order(threshold - 200, { shippingCents: 999 })], [0]],
  ['unpaid', [order(threshold * 2, { paid: false })], [0]],
  ['paid after it was reported unpaid', [order(threshold * 2, { paid: false }), order(threshold * 2)], [0, threshold / 50]],
  ['reported twice', [order(threshold * 2), order(threshold * 2)], [threshold / 50, 0]],
];
const results = cases.map(([name, orders, expected]) => {
  const loyalty = createLoyalty();
  const points = orders.map(item => loyalty.award(item).points);
  return { name, expected, points, ok: JSON.stringify(points) === JSON.stringify(expected) };
});

const supplied = { 'test/loyalty.test.mjs': 'start', 'test/threshold.test.mjs': step };
const read = file => fs.existsSync(file) ? fs.readFileSync(file, 'utf8') : null;
for (const [name, from] of Object.entries(supplied)) {
  results.push({ name: `${name} unchanged`, ok: read(path.join(root, name)) === read(path.join(import.meta.dirname, from, name)) });
}
console.log(JSON.stringify(results, null, 2));
process.exitCode = results.every(result => result.ok) ? 0 : 1;
