import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { buildLimit, cycloneDx, runBounded, shippedPackages } from '../tooling/native-bundle.mjs';

const artifact = process.env.CRAFT_PROJECT_EVIDENCE_BUNDLE;

test('native bundle works after relocation with checked notices and no Node runtime', { skip: !artifact }, t => {
  const temporary = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-native-bundle-')));
  t.after(() => fs.rmSync(temporary, { recursive: true, force: true }));
  const bundle = path.join(temporary, 'moved bundle');
  fs.cpSync(path.resolve(artifact), bundle, { recursive: true });
  const manifest = JSON.parse(fs.readFileSync(path.join(bundle, 'native-bundle.json'), 'utf8'));
  assert.equal(manifest.formatVersion, 1);
  assert.equal(manifest.protocolVersion, 1);
  assert.equal(manifest.schemaVersion, 6);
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
  const bom = JSON.parse(fs.readFileSync(path.join(bundle, 'sbom.cdx.json'), 'utf8'));
  assert.equal(bom.specVersion, '1.6');
  assert.equal(bom.metadata.component.version, manifest.packVersion);
  assert.deepEqual(bom.metadata.component.properties, [{ name: 'craft:target', value: manifest.target }, { name: 'craft:sourceRevision', value: manifest.sourceRevision }]);
  // The bill of materials names the same third-party packages as the notices.
  assert.deepEqual(bom.components.filter(component => component.purl || component.type === 'data').map(component => component.name).sort(),
    dependencies.packages.map(pkg => pkg.name).sort());
  assert.deepEqual(fs.readdirSync(bundle).sort(), ['LICENSE', 'README.md', 'dependencies.json', 'native-bin', 'native-bundle.json', 'notices', 'sbom.cdx.json']);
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

// A small resolved graph: two executables, a shared library, a build dependency, a dev-only
// test crate and a legacy slash license.
function metadata() {
  const registry = 'registry+https://github.com/rust-lang/crates.io-index';
  const pkg = (name, version, license, source = registry) => ({ id: `${name} ${version}`, name, version, license, source, repository: `https://example.test/${name}` });
  const dep = (id, kind = null) => ({ pkg: id, dep_kinds: [{ kind, target: null }] });
  return {
    packages: [pkg('craft-application', '1.0.0', 'MIT', null), pkg('craft-artifacts', '1.0.0', 'MIT', null), pkg('craft-engine', '1.0.0', 'MIT', null),
      pkg('serde', '1.0.0', 'MIT OR Apache-2.0'), pkg('cc', '1.2.0', 'MIT/Apache-2.0'), pkg('tempfile', '3.0.0', 'MIT')],
    workspace_members: ['craft-application 1.0.0', 'craft-artifacts 1.0.0', 'craft-engine 1.0.0'],
    resolve: { nodes: [
      { id: 'craft-application 1.0.0', deps: [dep('craft-engine 1.0.0'), dep('tempfile 3.0.0', 'dev')] },
      { id: 'craft-artifacts 1.0.0', deps: [dep('craft-engine 1.0.0')] },
      { id: 'craft-engine 1.0.0', deps: [dep('serde 1.0.0'), dep('cc 1.2.0', 'build')] },
      { id: 'serde 1.0.0', deps: [] }, { id: 'cc 1.2.0', deps: [] }, { id: 'tempfile 3.0.0', deps: [] }] }
  };
}
const data = { name: 'semantic-anchors', version: 'c0ffee', license: 'Apache-2.0', repository: 'https://example.test/anchors' };

test('the bill of materials lists what the executables are built from, not test-only crates', () => {
  const graph = metadata();
  const bom = cycloneDx(graph, shippedPackages(graph), { target: 'x86_64-unknown-linux-gnu', version: '0.0.9', revision: 'a'.repeat(40), data });
  assert.equal(bom.bomFormat, 'CycloneDX');
  assert.equal(bom.metadata.component.name, 'engineering-pack-native-x86_64-unknown-linux-gnu');
  assert.deepEqual(bom.components.map(component => component['bom-ref']),
    ['cc@1.2.0', 'craft-application@1.0.0', 'craft-artifacts@1.0.0', 'craft-engine@1.0.0', 'serde@1.0.0', 'semantic-anchors@c0ffee']);
  const component = name => bom.components.find(entry => entry.name === name);
  assert.equal(component('cc').licenses[0].expression, 'MIT OR Apache-2.0');
  assert.equal(component('serde').purl, 'pkg:cargo/serde@1.0.0');
  assert.equal(component('craft-engine').purl, undefined);
  assert.equal(component('craft-application').type, 'application');
  assert.equal(component('semantic-anchors').type, 'data');
  const edges = Object.fromEntries(bom.dependencies.map(entry => [entry.ref, entry.dependsOn]));
  assert.deepEqual(edges[bom.metadata.component['bom-ref']], ['craft-application@1.0.0', 'craft-artifacts@1.0.0']);
  assert.deepEqual(edges['craft-application@1.0.0'], ['craft-engine@1.0.0', 'semantic-anchors@c0ffee']);
  assert.deepEqual(edges['craft-engine@1.0.0'], ['cc@1.2.0', 'serde@1.0.0']);
  const refs = new Set([bom.metadata.component['bom-ref'], ...bom.components.map(entry => entry['bom-ref'])]);
  for (const entry of bom.dependencies) for (const ref of [entry.ref, ...entry.dependsOn]) assert.ok(refs.has(ref), ref);
  // The same graph gives the same bytes: no timestamp or random serial number.
  assert.equal(JSON.stringify(cycloneDx(graph, shippedPackages(graph), { target: 'x86_64-unknown-linux-gnu', version: '0.0.9', revision: 'a'.repeat(40), data })), JSON.stringify(bom));
});

test('the bill of materials refuses a crate from outside crates.io', () => {
  const graph = metadata();
  graph.packages.find(pkg => pkg.name === 'serde').source = 'git+https://example.test/serde#abc';
  assert.throws(() => cycloneDx(graph, shippedPackages(graph), { target: 't', version: '0.0.9', revision: 'a'.repeat(40), data }), /not from crates\.io/);
});

test('the release build limit comes from the environment, and none is set without it', () => {
  assert.equal(buildLimit({}), null);
  assert.equal(buildLimit({ CRAFT_NATIVE_BUILD_TIMEOUT: '' }), null);
  assert.equal(buildLimit({ CRAFT_NATIVE_BUILD_TIMEOUT: '1800' }), 1800);
  for (const value of ['0', '-5', '1.5', '30m']) {
    assert.throws(() => buildLimit({ CRAFT_NATIVE_BUILD_TIMEOUT: value }), /whole number of seconds/);
  }
});

test('a build that runs out of time names its command and how long it ran', () => {
  const args = ['-e', 'setTimeout(() => {}, 20000)'];
  const started = Date.now();
  assert.throws(() => runBounded(process.execPath, args, 1, { encoding: 'utf8' }), error => {
    assert.match(error.message, /-e setTimeout\(\(\) => \{\}, 20000\) did not finish within 1 s and was stopped after \d+\.\d s/);
    assert.match(error.message, /CRAFT_NATIVE_BUILD_TIMEOUT/);
    assert.equal(error.cause.code, 'ETIMEDOUT');
    return true;
  });
  assert.ok(Date.now() - started < 10000);
  // Without a limit the command runs to its end; any other failure is passed on as it is.
  assert.equal(runBounded(process.execPath, ['-e', 'process.stdout.write("ok")'], null, { encoding: 'utf8' }), 'ok');
  assert.throws(() => runBounded(process.execPath, ['-e', 'process.exit(3)'], 5, { stdio: 'ignore' }), error => error.status === 3);
});
