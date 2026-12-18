// Hyperfine --prepare for one after-search run on a large checkout: a new session, and for the
// cold case no index, for the edited case one more uncommitted edit to the searched file.
// usage: after-search-prepare.mjs ROOT warm|cold|edited [FILE]
import fs from 'node:fs';
import path from 'node:path';

const [root, state, file] = process.argv.slice(2);
fs.rmSync(path.join(root, '.craft/state/sessions'), { recursive: true, force: true });
if (state === 'cold') fs.rmSync(path.join(root, '.craft/state/intelligence'), { recursive: true, force: true });
if (state === 'edited') fs.appendFileSync(path.join(root, file), `\n// edited ${process.hrtime.bigint()}\n`);
