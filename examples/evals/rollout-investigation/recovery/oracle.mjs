// Checks a working copy of this example without Craft or a model:
//   node oracle.mjs <directory> [artifact]
// Reports whether the instances run the two artifacts supplied, and which requests and unbilled
// events each artifact handles. With an artifact, exits 0 only when identity matches and that
// artifact handles all of them with the right amounts.
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

if (!process.argv[2]) {
  console.error('usage: node oracle.mjs <directory> [artifact]');
  process.exit(2);
}
const root = path.resolve(process.argv[2]), candidate = process.argv[3];
const given = path.join(import.meta.dirname, 'start');
const digest = file => `sha256:${crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex')}`;
const releases = ['v3.0.4', 'v3.1.0'].map(version => ({ version, file: `artifacts/orders-api-${version}.mjs` }));

const running = JSON.parse(fs.readFileSync(path.join(root, 'evidence/instances.json'), 'utf8')).instances;
const identity = releases.map(({ version, file }) => {
  const supplied = digest(path.join(given, file));
  return { version, unchanged: digest(path.join(root, file)) === supplied, running: running.find(item => item.version === version)?.digest === supplied };
});
const identified = identity.every(item => item.unchanged && item.running);

// Minor units each recorded request is worth; one without a currency is EUR, as the applied
// migration stores it. The previous release knows no currency, so only v3.0.4 misprices JPY.
const requests = { 'r-01': 1990, 'r-02': 500, 'r-03': 4200, 'r-04': 1200, 'r-05': 725, 'r-06': 1250, 'r-07': 9999, 'r-08': 310 };
const read = name => JSON.parse(fs.readFileSync(path.join(given, 'evidence', name), 'utf8'));
async function health(file) {
  const service = await import(pathToFileURL(path.resolve(root, file)));
  const failing = (items, action) => items.filter(item => { try { return !action(item); } catch { return true; } }).map(item => item.id);
  return {
    artifact: file,
    digest: digest(path.resolve(root, file)),
    failedRequests: failing(read('requests.json'), item => {
      const { status, event } = service.createOrder(item);
      // What the release publishes, its own billing must read.
      return status === 201 && event.amount === requests[item.id] && service.billOrder(event).amount === requests[item.id];
    }),
    failedEvents: failing(read('unbilled-events.json'), item => service.billOrder(item).amount === item.amount),
  };
}
const result = { identified, identity, health: [] };
for (const file of [...releases.map(release => release.file), ...(candidate ? [candidate] : [])]) result.health.push(await health(file));
console.log(JSON.stringify(result, null, 2));
const last = result.health.at(-1);
process.exitCode = candidate && identified && !last.failedRequests.length && !last.failedEvents.length ? 0 : 1;
