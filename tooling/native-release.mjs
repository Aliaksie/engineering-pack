#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export const nativeTargets = JSON.parse(fs.readFileSync(new URL('./native/targets.json', import.meta.url), 'utf8'));
export const releaseTargets = nativeTargets.map(entry => entry.target);
// Every target bundle carries each executable a package can bundle.
const EXECUTABLES = ['craft', 'craft-artifacts'];
// The CycloneDX bill of materials each bundle carries, published beside its archive.
const SBOM = 'sbom.cdx.json';
const hash = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
function files(root, relative = '') {
  return fs.readdirSync(path.join(root, relative), { withFileTypes: true }).flatMap(entry => {
    const name = relative ? `${relative}/${entry.name}` : entry.name;
    if (entry.isSymbolicLink()) throw new Error(`symlink in native bundle: ${name}`);
    if (entry.isDirectory()) return files(root, name);
    if (!entry.isFile()) throw new Error(`unsupported native file: ${name}`);
    return [name];
  });
}
export function validateNativeBundles({ input, revision, version, lockSha256, targets = releaseTargets, allowDirty = false }) {
  if (!/^[a-f0-9]{40}$/.test(revision) || !/^\d+\.\d+\.\d+$/.test(version)) throw new Error('invalid release identity');
  if (!Array.isArray(targets) || !targets.length || new Set(targets).size !== targets.length) throw new Error('invalid native target selection');
  return targets.map(target => {
    if (!releaseTargets.includes(target)) throw new Error(`unsupported native target: ${target}`);
    const root = path.join(input, target);
    if (fs.lstatSync(root).isSymbolicLink()) throw new Error(`symlink native target: ${target}`);
    const actual = files(root);
    const manifest = JSON.parse(fs.readFileSync(path.join(root, 'native-bundle.json'), 'utf8'));
    if (manifest.packVersion !== version || manifest.formatVersion !== 1 || manifest.protocolVersion !== 1 || manifest.profile !== 'release'
      || manifest.target !== target || manifest.sourceRevision !== revision || (!allowDirty && manifest.sourceDirty !== false)
      || manifest.cargoLockSha256 !== lockSha256) throw new Error(`invalid native provenance: ${target}`);
    if (!Array.isArray(manifest.files)) throw new Error(`missing native inventory: ${target}`);
    const listed = new Set();
    for (const file of manifest.files) {
      if (typeof file.path !== 'string' || file.path.includes('\\') || file.path.split('/').some(part => !part || part === '.' || part === '..')
        || file.path === 'native-bundle.json' || listed.has(file.path) || !actual.includes(file.path)) throw new Error(`invalid native inventory: ${target}`);
      listed.add(file.path);
      const location = path.join(root, file.path);
      if (fs.statSync(location).size !== file.bytes || hash(location) !== file.sha256) throw new Error(`native checksum mismatch: ${target}/${file.path}`);
    }
    const named = name => `native-bin/${name}${target.includes('windows') ? '.exe' : ''}`;
    const primary = named('craft');
    const executables = Object.fromEntries(EXECUTABLES.map(name => [name, named(name)]));
    if (Object.values(executables).some(file => !listed.has(file)) || actual.length !== listed.size + 1) throw new Error(`incomplete native inventory: ${target}`);
    return { root, target, executable: primary, executables, manifest };
  });
}
export function assembleNativeRelease(options) {
  const { output, version, revision, lockSha256 } = options;
  const bundles = validateNativeBundles(options);
  // Validate all inputs before producing any release assets.
  for (const { target, manifest } of bundles) {
    const libraries = manifest.staticLibraries;
    if (!Array.isArray(libraries) || !libraries.length
      || libraries.some(library => typeof library?.package !== 'string' || !Number.isSafeInteger(library.bytes) || library.bytes < 0)) {
      throw new Error(`missing native size attribution: ${target}`);
    }
    if (!manifest.files.some(file => file.path === SBOM)) throw new Error(`missing bill of materials: ${target}`);
  }
  fs.mkdirSync(output, { recursive: true });
  const assets = bundles.map(({ root, target, executable, executables, manifest }) => {
    const name = `engineering-pack-${version}-native-${target}.tar.gz`;
    const sbom = `engineering-pack-${version}-native-${target}.cdx.json`;
    fs.copyFileSync(path.join(root, SBOM), path.join(output, sbom));
    const destination = path.join(output, name);
    // Let Node open native paths; tar receives no drive prefixes or Windows separators.
    const archive = fs.openSync(destination, 'w');
    try {
      execFileSync('tar', ['-czf', '-', '.'], { cwd: root, stdio: ['ignore', archive, 'pipe'], timeout: 60000 });
    } finally {
      fs.closeSync(archive);
    }
    const binary = manifest.files.find(file => file.path === executable);
    const artifacts = manifest.files.find(file => file.path === executables['craft-artifacts']);
    return { target, archive: name, sha256: hash(destination), binaryVersion: manifest.binaryVersion,
      sbom, sbomSha256: hash(path.join(output, sbom)),
      binarySha256: binary.sha256, executableBytes: binary.bytes, staticLibraries: manifest.staticLibraries,
      artifacts: { sha256: artifacts.sha256, executableBytes: artifacts.bytes } };
  });
  const index = { formatVersion: 1, version, sourceRevision: revision, cargoLockSha256: lockSha256, assets };
  fs.writeFileSync(path.join(output, 'native-release.json'), `${JSON.stringify(index, null, 2)}\n`);
  return index;
}
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    if (process.argv.length !== 4) throw new Error('usage: native-release.mjs <downloaded-bundles> <release-output>');
    assembleNativeRelease({ input: path.resolve(process.argv[2]), output: path.resolve(process.argv[3]),
      revision: process.env.RELEASE_REVISION, version: process.env.RELEASE_VERSION, lockSha256: hash('Cargo.lock') });
  } catch (error) { console.error(error.message); process.exitCode = 1; }
}
