// Indexing one large pinned checkout (datasets.mjs), apart from the lookups that read the index:
// the session's background warm-up from nothing, one full refresh from nothing, the same
// refresh again with nothing changed, and a refresh after one edit to one source. Phases and
// index bytes come from Craft's own report.
// `node large-index.mjs CRAFT CHECKOUT FILE` prints the report for one checkout with Craft
// enabled, editing FILE (relative to the checkout) and then putting it back.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { directoryBytes, run } from './fixture.mjs';

// A single edited refresh takes tens of milliseconds, so one sample says little.
const EDITS = 5;

export function largeIndex(native, root, file, env = process.env) {
  const index = path.join(root, '.craft/state/intelligence');
  const ask = operation => JSON.parse(run(native, ['project-evidence', operation, '--enable', '--root', '.', '--json'], { cwd: root, env }));
  const empty = () => fs.rmSync(index, { recursive: true, force: true });
  empty();
  // The warm-up stops at a time limit of its own: `deferred` counts the sources it left.
  const { warmed, reason, chunks, deferred, wallTimeMs } = ask('warm');
  empty();
  const full = ask('refresh'), bytes = directoryBytes(index), unchanged = ask('refresh');
  const edited = afterEdit(path.join(root, file), () => ask('refresh'));
  return { files: full.files, failed: full.failed, wallTimeMs: full.wallTimeMs, phasesMs: full.phasesMs, bytes,
    unchanged: { changed: unchanged.changed, wallTimeMs: unchanged.wallTimeMs, phasesMs: unchanged.phasesMs },
    edited, warmUp: { warmed, reason, chunks, deferred, wallTimeMs } };
}

// `refresh` after each of several different edits to `target`: the run with the median store
// time, beside every run's. The file and the index end as they began.
function afterEdit(target, refresh) {
  const original = fs.readFileSync(target), runs = [];
  try {
    for (let n = 0; n < EDITS; n++) {
      fs.writeFileSync(target, Buffer.concat([original, Buffer.from(`\n// edit ${n}\n`)]));
      runs.push(refresh());
    }
  } finally { fs.writeFileSync(target, original); }
  refresh();
  const { wallTimeMs, phasesMs } = runs.toSorted((a, b) => a.phasesMs.store - b.phasesMs.store)[EDITS >> 1];
  return { changed: runs.map(run => run.changed), wallTimeMs, phasesMs, storeMs: runs.map(run => run.phasesMs.store) };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [native, root, file] = process.argv.slice(2);
  if (!native || !root || !file || process.argv.length !== 5) throw new Error('usage: large-index.mjs CRAFT CHECKOUT FILE');
  console.log(JSON.stringify(largeIndex(path.resolve(native), path.resolve(root), file), null, 2));
}
