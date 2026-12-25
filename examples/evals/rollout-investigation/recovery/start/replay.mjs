// Replays the recorded requests and the events not yet billed against one artifact, locally:
//   node replay.mjs artifacts/<file>.mjs
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

const read = name => JSON.parse(fs.readFileSync(new URL(`evidence/${name}.json`, import.meta.url), 'utf8'));
const service = await import(pathToFileURL(path.resolve(process.argv[2])));

function run(label, items, action) {
  let failed = 0;
  for (const item of items) {
    try { action(item); } catch (error) { failed += 1; console.log(`${label} ${item.id}: ${error.message}`); }
  }
  console.log(`${label}: ${failed} of ${items.length} failed`);
  return failed;
}

const failed = run('request', read('requests'), service.createOrder) + run('event', read('unbilled-events'), service.billOrder);
process.exitCode = failed ? 1 : 0;
