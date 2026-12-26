// Indexing one large pinned checkout (datasets.mjs), apart from the lookups that read the index:
// the session's background warm-up from nothing, one full refresh from nothing, and the same
// refresh again with nothing changed. Phases and index bytes come from Craft's own report.
// `node large-index.mjs CRAFT CHECKOUT` prints the report for one checkout with Craft enabled.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { directoryBytes, run } from './fixture.mjs';

export function largeIndex(native, root, env = process.env) {
  const index = path.join(root, '.craft/state/intelligence');
  const ask = operation => JSON.parse(run(native, ['project-evidence', operation, '--enable', '--root', '.', '--json'], { cwd: root, env }));
  const empty = () => fs.rmSync(index, { recursive: true, force: true });
  empty();
  // The warm-up stops at a time limit of its own: `deferred` counts the sources it left.
  const { warmed, reason, chunks, deferred, wallTimeMs } = ask('warm');
  empty();
  const full = ask('refresh'), bytes = directoryBytes(index), unchanged = ask('refresh');
  return { files: full.files, failed: full.failed, wallTimeMs: full.wallTimeMs, phasesMs: full.phasesMs, bytes,
    unchanged: { changed: unchanged.changed, wallTimeMs: unchanged.wallTimeMs, phasesMs: unchanged.phasesMs },
    warmUp: { warmed, reason, chunks, deferred, wallTimeMs } };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [native, root] = process.argv.slice(2);
  if (!native || !root || process.argv.length !== 4) throw new Error('usage: large-index.mjs CRAFT CHECKOUT');
  console.log(JSON.stringify(largeIndex(path.resolve(native), path.resolve(root)), null, 2));
}
