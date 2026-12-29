import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { files } from '../lib/capabilities.mjs';
import { writeJson } from './export.mjs';
import { RUNTIMES } from './launcher.mjs';

// The SHA-256 of every file a package ships, which `craft doctor` compares an install with.
export const PACKAGE_FILES = 'support/files.json';
// Native bundles are installed later and carry their own digests; a desktop leaves its own files.
const NATIVE = Object.values(RUNTIMES).map(({ directory }) => `support/${directory}/`);
const LEFT_OUT = new Set(['.DS_Store', 'Thumbs.db', 'desktop.ini']);

// Written last: a file changed after it would read as a damaged install.
export function recordPackageFiles(root) {
  const digests = files(root)
    .map(file => [path.relative(root, file).split(path.sep).join('/'), file])
    .filter(([name]) => name !== PACKAGE_FILES && !LEFT_OUT.has(path.posix.basename(name))
      && !NATIVE.some(directory => name.startsWith(directory)))
    .sort(([a], [b]) => (a < b ? -1 : 1))
    .map(([name, file]) => [name, createHash('sha256').update(fs.readFileSync(file)).digest('hex')]);
  writeJson(root, PACKAGE_FILES, { formatVersion: 1, files: Object.fromEntries(digests) });
}
