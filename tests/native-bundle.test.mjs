import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';

const artifact = process.env.CRAFT_PROJECT_EVIDENCE_BUNDLE;

test('native bundle works after relocation with checked notices and no Node runtime', { skip: !artifact }, t => {
  const temporary = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-native-bundle-')));
  t.after(() => fs.rmSync(temporary, { recursive: true, force: true }));
  const bundle = path.join(temporary, 'moved bundle');
  fs.cpSync(path.resolve(artifact), bundle, { recursive: true });
  const manifest = JSON.parse(fs.readFileSync(path.join(bundle, 'native-bundle.json'), 'utf8'));
  assert.equal(manifest.formatVersion, 1);
  assert.equal(manifest.protocolVersion, 1);
  assert.equal(manifest.schemaVersion, 5);
  assert.equal(manifest.profile, 'release');
  assert.deepEqual(manifest.providers.map(provider => provider.split(/-tree-sitter-|\//)[0]).sort(),
    ['c', 'config-keys', 'cpp', 'csharp', 'go', 'java', 'javascript', 'markdown-sections', 'php', 'python', 'ruby', 'rust', 'tsx', 'typescript']);
  assert.ok(manifest.files.length > 4);
  // Every compiled grammar is attributed, and together they are most of the executable's bytes.
  const grammars = manifest.staticLibraries.filter(library => /^tree-sitter-[^@]+@/.test(library.package));
  assert.deepEqual(grammars.map(library => library.package.split('@')[0].slice('tree-sitter-'.length)).sort(),
    ['c', 'c-sharp', 'cpp', 'go', 'java', 'javascript', 'php', 'python', 'ruby', 'rust', 'typescript']);
  assert.ok(grammars.every(library => library.bytes > 0));
  assert.ok(manifest.staticLibraries.some(library => library.package.startsWith('libsqlite3-sys@')));
  for (const entry of manifest.files) {
    assert.ok(!path.isAbsolute(entry.path) && !entry.path.split('/').includes('..'));
    const bytes = fs.readFileSync(path.join(bundle, entry.path));
    assert.equal(bytes.length, entry.bytes);
    assert.equal(createHash('sha256').update(bytes).digest('hex'), entry.sha256);
  }
  const dependencies = JSON.parse(fs.readFileSync(path.join(bundle, 'dependencies.json'), 'utf8'));
  for (const name of ['tree-sitter-java', 'tree-sitter-cpp', 'tree-sitter-ruby', 'tree-sitter-typescript', 'tree-sitter-javascript', 'tree-sitter-rust', 'rusqlite', 'libsqlite3-sys', 'unicode-ident']) {
    const dependency = dependencies.packages.find(pkg => pkg.name === name);
    assert.ok(dependency?.notices.length);
    for (const notice of dependency.notices) assert.ok(fs.readFileSync(path.join(bundle, notice), 'utf8').length > 100);
  }
  const anchors = dependencies.packages.find(pkg => pkg.name === 'semantic-anchors');
  assert.equal(anchors?.license, 'Apache-2.0');
  assert.match(fs.readFileSync(path.join(bundle, 'notices/semantic-anchors/NOTICE'), 'utf8'), new RegExp(anchors.version));
  assert.match(fs.readFileSync(path.join(bundle, 'notices/semantic-anchors/LICENSE'), 'utf8'), /Apache License/);
  const sqlite = dependencies.packages.find(pkg => pkg.name === 'libsqlite3-sys');
  const sqliteNotice = sqlite.notices.find(notice => path.posix.basename(notice) === 'SQLite-NOTICE');
  assert.ok(sqliteNotice, 'bundled SQLite source notice is declared');
  assert.match(fs.readFileSync(path.join(bundle, sqliteNotice), 'utf8'), /disclaims copyright/);
  assert.deepEqual(fs.readdirSync(bundle).sort(), ['LICENSE', 'README.md', 'dependencies.json', 'native-bin', 'native-bundle.json', 'notices']);
  const root = path.join(temporary, 'selected');
  fs.mkdirSync(root);
  execFileSync('git', ['init', '--quiet', root]);
  fs.writeFileSync(path.join(root, 'source.js'), 'export const saved = 1;');
  fs.writeFileSync(path.join(root, 'Source.java'), 'class Source { void caller() { ping(); } void ping() {} }');
  const craft = path.join(bundle, 'native-bin', `craft${process.platform === 'win32' ? '.exe' : ''}`);
  const run = (operation, args = [], enable = true) => JSON.parse(execFileSync(craft,
    ['project-evidence', operation, ...(enable ? ['--enable'] : []), '--root', root, '--json', ...args],
    { cwd: temporary, encoding: 'utf8' }));
  assert.equal(run('version').binaryVersion, manifest.binaryVersion);
  assert.equal(run('refresh').changed, 2);
  const result = run('query', ['--value', 'ping', '--verify']);
  const call = result.results.find(row => row.kind === 'java:invokes-syntax');
  assert.equal(result.sources[call.path].verification, 'verified-selected-source');
  assert.equal(run('query', ['--field', 'id', '--value', call.container.id]).results[0].name, 'caller');
  assert.equal(run('refresh').reused, 2);
  // Without --enable nothing in the repository or its private state is read or written.
  const sourceBefore = fs.readFileSync(path.join(root, 'source.js'), 'utf8');
  const stateBefore = fs.readdirSync(path.join(root, '.craft'), { recursive: true }).sort();
  assert.equal(run('status', [], false).enabled, false);
  assert.equal(fs.readFileSync(path.join(root, 'source.js'), 'utf8'), sourceBefore);
  assert.deepEqual(fs.readdirSync(path.join(root, '.craft'), { recursive: true }).sort(), stateBefore);
});
