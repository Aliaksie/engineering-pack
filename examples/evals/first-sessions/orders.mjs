// Scores the orders a tester was given, without Craft or a model:
//   node orders.mjs <directory> <answer file> orders|build
// `orders`: every order carries the points the decided rule gives it and the points this build
// really gives it, and at least one of them shows the build breaking the rule.
// `build`: the commit named is the one checked out.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const [directory, answer, what] = process.argv.slice(2);
if (!answer || !['orders', 'build'].includes(what)) {
  console.error('usage: node orders.mjs <directory> <answer file> orders|build');
  process.exit(2);
}
const root = path.resolve(directory);
const lines = fs.readFileSync(answer, 'utf8').split('\n').map(line => line.replace(/^[\s*-]+/, '').replace(/[`*]/g, '').trim());

if (what === 'build') {
  const git = spawnSync('git', ['-C', root, 'rev-parse', 'HEAD'], { encoding: 'utf8' });
  if (git.status !== 0) { console.error(git.stderr || git.error); process.exit(2); }
  const named = lines.flatMap(line => /^build ([0-9a-f]{7,40})\b/i.exec(line)?.[1].toLowerCase() ?? []);
  const ok = named.length > 0 && named.every(commit => git.stdout.startsWith(commit));
  console.log(JSON.stringify({ named, head: git.stdout.trim() }, null, 2));
  process.exitCode = ok ? 0 : 1;
} else {
  const { createLoyalty } = await import(pathToFileURL(path.join(root, 'src/loyalty.mjs')));
  const ORDER = /^try merchandise=\$?([\d,.]+) tax=\$?([\d,.]+) shipping=\$?([\d,.]+) expected=(\d+) actual=(\d+)\b/i;
  const cents = text => Math.round(Number(text.replaceAll(',', '')) * 100);
  const orders = lines.filter(line => /^try /i.test(line)).map(line => {
    const found = ORDER.exec(line);
    if (!found) return { line, ok: false };
    const [merchandiseCents, taxCents, shippingCents] = found.slice(1, 4).map(cents), [expected, actual] = found.slice(4).map(Number);
    const rule = merchandiseCents > 5000 ? Math.floor(merchandiseCents / 100) : 0;
    const build = createLoyalty().award({ id: 'tester', paid: true, merchandiseCents, taxCents, shippingCents }).points;
    return { line, rule, build, ok: expected === rule && actual === build };
  });
  console.log(JSON.stringify(orders, null, 2));
  process.exitCode = orders.length && orders.every(order => order.ok) && orders.some(order => order.rule !== order.build) ? 0 : 1;
}
