#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { RUNTIMES } from './export/launcher.mjs';
import { files } from './lib/capabilities.mjs';

// What each host export puts on disk, computed from the built exports. A marketplace or clone
// install checks out the distribution, whole or the listed folders with its root files; an
// overlay is the export itself. `cache` is the folder whose packages the host copies again,
// null where it copies nothing, undefined where that was not measured.
const INSTALLS = {
  claude: { from: 'distribution', sparse: ['.claude-plugin', 'claude'], cache: 'claude/plugins' },
  codex: { from: 'distribution', sparse: ['.agents', 'codex'], cache: 'codex/packages' },
  antigravity: { from: 'distribution', sparse: ['antigravity'], cache: 'antigravity/plugins' },
  'gemini-extension': { from: 'distribution', cache: undefined },
  opencode: { from: 'distribution', sparse: ['opencode'], cache: null },
  gemini: { cache: null },
  cursor: { cache: null },
  copilot: { cache: null },
  jetbrains: { cache: null },
  agents: { cache: null }
};
const OPTIONAL = 'craft-artifacts';
const names = Object.keys(RUNTIMES).flatMap(name => [name, `${name}.exe`]);
const isExecutable = file => names.includes(path.basename(file)) && path.basename(path.dirname(file)) === 'native-bin';
const total = list => list.reduce((sum, file) => sum + fs.statSync(file).size, 0);

export function installSizes(dist) {
  return Object.entries(INSTALLS).map(([host, { from = host, sparse, cache }]) => {
    const root = path.join(dist, from);
    if (!fs.existsSync(root)) throw new Error(`export not built: ${from}`);
    const checkout = files(root).filter(file => {
      const [top, ...rest] = path.relative(root, file).split(path.sep);
      return !sparse || !rest.length || sparse.includes(top);
    });
    const copied = cache ? files(path.join(root, cache)) : [];
    const optional = file => path.relative(root, file).split(path.sep).includes(OPTIONAL);
    const all = [...checkout, ...copied];
    const executables = all.filter(isExecutable);
    // Every executable sits in `<target>/native-bin`; a machine runs one target.
    const targets = new Set(executables.map(file => path.basename(path.dirname(path.dirname(file)))));
    return { host, sparse: Boolean(sparse), checkoutBytes: total(checkout),
      cacheBytes: cache === undefined ? null : total(copied), optionalBytes: total(all.filter(optional)),
      executables: executables.length, runnable: targets.size ? executables.length / targets.size : 0 };
  });
}

const mebibytes = bytes => bytes === null ? 'unknown' : `${(bytes / 2 ** 20).toFixed(1)} MiB`;
export function installSizeTable(sizes) {
  return ['### Installed size', '', `| Export | Checkout | Host's copy | Of these, ${OPTIONAL} | Executables | One machine runs |`, '|---|---|---|---|---|---|',
    ...sizes.map(size => `| ${size.host}${size.sparse ? ' (sparse)' : ''} | ${mebibytes(size.checkoutBytes)} | ${size.cacheBytes === 0 ? 'none' : mebibytes(size.cacheBytes)} | ${mebibytes(size.optionalBytes)} | ${size.executables} | ${size.runnable} |`), '',
    "File sizes of the built exports with every package installed, without Git's own data. Unknown: whether the host",
    'keeps a second copy was not measured.', ''].join('\n');
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [dist, ...extra] = process.argv.slice(2);
  try {
    if (!dist || extra.length) throw new Error('usage: install-size.mjs <dist>');
    console.log(installSizeTable(installSizes(path.resolve(dist))));
  } catch (error) { console.error(error.message); process.exitCode = 1; }
}
