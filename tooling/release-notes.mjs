import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parseVersion } from './version.mjs';

export function changelogNotes(text, version) {
  parseVersion(version);
  const sections = [...text.matchAll(/^## ([^\r\n]+)\r?$/gm)];
  const matches = sections.filter(section => section[1] === version);
  if (matches.length !== 1) throw new Error('release requires exactly one changelog entry for its version');
  const section = matches[0], index = sections.indexOf(section);
  const body = text.slice(section.index + section[0].length, sections[index + 1]?.index).trim();
  if (!body || !/\S/.test(body.replace(/^#+[^\r\n]*$/gm, ''))) throw new Error('release changelog entry is empty');
  return `${body}\n`;
}

const mebibytes = bytes => `${(bytes / 2 ** 20).toFixed(1)} MiB`;

// The executable's size per target and the share its compiled tree-sitter grammars take, from the
// release's native-release.json.
export function sizeNotes(index) {
  const rows = index.assets.map(asset => {
    const grammars = asset.staticLibraries.filter(library => /^tree-sitter-[^@]+@/.test(library.package))
      .reduce((sum, library) => sum + library.bytes, 0);
    const share = Math.round(grammars / asset.executableBytes * 100);
    return `| ${asset.target} | ${mebibytes(asset.executableBytes)} | ${mebibytes(grammars)} (${share}%) |`;
  });
  return ['### Native runtime size', '', '| Target | Executable | Compiled grammars |', '|---|---|---|', ...rows, '',
    'Compiled grammars are the tree-sitter grammar libraries the executable links. The linker can drop parts of them,',
    'so their share is an upper bound.', ''].join('\n');
}

export const releaseNotes = (root, version) => changelogNotes(fs.readFileSync(path.join(root, 'CHANGELOG.md'), 'utf8'), version);

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const [version, output, nativeIndex, ...extra] = process.argv.slice(2);
    if (!version || !output || extra.length) throw new Error('usage: node tooling/release-notes.mjs VERSION OUTPUT [NATIVE_RELEASE_JSON]');
    const root = fileURLToPath(new URL('../', import.meta.url));
    const sizes = nativeIndex ? `\n${sizeNotes(JSON.parse(fs.readFileSync(nativeIndex, 'utf8')))}` : '';
    fs.writeFileSync(output, releaseNotes(root, version) + sizes, { flag: 'wx' });
  } catch (error) { process.stderr.write(`${error.message}\n`); process.exitCode = 1; }
}
