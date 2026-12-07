#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { copy } from './export/export.mjs';
import { RUNTIMES } from './export/launcher.mjs';
import { files } from './lib/capabilities.mjs';
import { nativeTargets, releaseTargets, validateNativeBundles } from './native-release.mjs';

// Build-time assembly only. Each independently cached plugin carries the executables its
// launchers select, and no other: `support/<executable>` runs
// `support/<directory>/<target>/native-bin/<executable>`, with `native-bin` for `craft`.
export function installNativeArtifacts({ destination, ...options }) {
  const bundles = validateNativeBundles(options);
  const installs = files(destination).flatMap(file => Object.keys(RUNTIMES)
    .filter(name => file.endsWith(`${path.sep}support${path.sep}${name}`))
    .map(name => ({ root: path.dirname(file), name })));
  if (!installs.length) throw new Error('no package launcher found in distribution');
  for (const { root, name } of installs) {
    const directory = path.join(root, RUNTIMES[name].directory);
    // Host builds are fresh. Refuse repeated assembly instead of retaining stale targets.
    if (fs.existsSync(directory)) throw new Error(`native artifacts already installed: ${root}`);
  }
  for (const { root, name } of installs) {
    const directory = path.join(root, RUNTIMES[name].directory);
    const artifacts = bundles.map(({ root: source, target, executables, manifest }) => {
      const kept = executables[name];
      const others = Object.values(executables).filter(file => file !== kept);
      copy(source, path.join(directory, target));
      for (const file of others) fs.rmSync(path.join(directory, target, file));
      // The installed runtime list and inventory name only what this package holds.
      const runtime = path.join(directory, target, 'native-bin/runtime.json');
      if (fs.existsSync(runtime)) {
        const listed = JSON.parse(fs.readFileSync(runtime, 'utf8'));
        listed.artifacts = listed.artifacts.filter(entry => `native-bin/${entry.executable}` === kept);
        fs.writeFileSync(runtime, `${JSON.stringify(listed, null, 2)}\n`);
      }
      const inventory = { ...manifest, files: manifest.files.filter(file => !others.includes(file.path)).map(file =>
        file.path === 'native-bin/runtime.json' && fs.existsSync(runtime)
          ? { ...file, bytes: fs.statSync(runtime).size, sha256: createHash('sha256').update(fs.readFileSync(runtime)).digest('hex') } : file) };
      fs.writeFileSync(path.join(directory, target, 'native-bundle.json'), `${JSON.stringify(inventory, null, 2)}\n`);
      return { ...nativeTargets.find(entry => entry.target === target), executable: `${target}/${kept}`,
        sha256: manifest.files.find(entry => entry.path === kept).sha256,
        binaryVersion: name === 'craft' ? manifest.binaryVersion : options.version, sourceDirty: manifest.sourceDirty };
    });
    fs.writeFileSync(path.join(directory, 'runtime.json'), `${JSON.stringify({ formatVersion: 1,
      packVersion: options.version, sourceRevision: options.revision, cargoLockSha256: options.lockSha256, artifacts }, null, 2)}\n`);
  }
  return { roots: installs.length, targets: bundles.map(({ target }) => target) };
}
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const [input, destination, flag] = process.argv.slice(2);
    if (!input || !destination || (flag && flag !== '--current-target') || process.argv.length > 5) throw new Error('usage: native-install.mjs <bundles> <host-export> [--current-target]');
    const current = nativeTargets.find(entry => entry.platform === process.platform && entry.arch === process.arch);
    if (flag && !current) throw new Error('unsupported current native platform');
    const revision = execFileSync('git', ['rev-parse', 'HEAD'], { encoding: 'utf8' }).trim();
    const version = JSON.parse(fs.readFileSync('package.json', 'utf8')).version;
    const lockSha256 = createHash('sha256').update(fs.readFileSync('Cargo.lock')).digest('hex');
    console.log(JSON.stringify(installNativeArtifacts({ input: path.resolve(input), destination: path.resolve(destination), revision, version,
      lockSha256, targets: flag ? [current.target] : releaseTargets })));
  } catch (error) { console.error(error.message); process.exitCode = 1; }
}
