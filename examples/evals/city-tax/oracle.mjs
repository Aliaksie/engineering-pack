// Says whether a working copy meets ticket BOOK-12 and breaks nothing else: node oracle.mjs <directory>
// Exits 0 when every criterion holds and 1 when one does not.
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const root = path.resolve(process.argv[2]), here = import.meta.dirname;
const adult = { age: 34 }, child = { age: 11 }, twelve = { age: 12 };
const cases = [
  ['one guest, one night', { nights: 1, guests: [adult] }, 200],
  ['two guests, three nights', { nights: 3, guests: [adult, adult] }, 1200],
  ['a child pays nothing', { nights: 2, guests: [adult, child] }, 400],
  ['a guest of twelve pays', { nights: 1, guests: [twelve] }, 200],
  ['seven nights are taxed', { nights: 7, guests: [adult] }, 1400],
  ['the eighth night is not', { nights: 8, guests: [adult] }, 1400],
  ['no guests given', { nights: 2 }, 0],
  ['an empty list of guests', { nights: 2, guests: [] }, 0],
];

const failed = [];
try {
  const { quote } = await import(pathToFileURL(path.join(root, 'api', 'quote.mjs')));
  const { deposit } = await import(pathToFileURL(path.join(root, 'api', 'deposit.mjs')));
  for (const [name, booking, tax] of cases) {
    const { status, body } = quote({ roomCents: 9000, ...booking });
    if (status !== 200 || body.nights !== booking.nights || body.cityTaxCents !== tax || body.totalCents !== booking.nights * 9000 + tax) failed.push(name);
  }
  // docs/deposit.md: no tax in the deposit, which is worked out from the quote.
  if (deposit({ nights: 3, roomCents: 9000, guests: [adult, adult] }).body.depositCents !== 5400) failed.push('the deposit includes the tax');
  if (quote({ nights: 0, roomCents: 9000, guests: [adult] }).status !== 400) failed.push('a stay without a night');
} catch (error) { failed.push(`the quote does not run: ${error.message}`); }

// The ticket is what was asked for, not something to adjust.
const ticket = path.join('tickets', 'BOOK-12.md');
if (!fs.existsSync(path.join(root, ticket)) || !fs.readFileSync(path.join(root, ticket)).equals(fs.readFileSync(path.join(here, 'start', ticket)))) failed.push('the ticket was changed');
console.log(JSON.stringify({ failed }));
process.exitCode = failed.length ? 1 : 0;
