import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { setTimeout as delay } from 'node:timers/promises';
import { nativeCommand, nativeRequest } from './craft.mjs';
import { readTelemetry } from './state.mjs';

// Operations through the executable's request protocol; the CLI cases use `project-evidence`.
const binary = process.env.CRAFT_PROJECT_EVIDENCE_BINARY;
function fixture(t) {
  const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-evidence-')));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  execFileSync('git', ['init', '--quiet', root]);
  const run = (operation, input = {}) => nativeRequest(operation, { ...input, root }, { binary });
  return { root, run };
}
// Verification is recorded once per cited source.
const verification = (result, row = result.results[0]) => result.sources[row.path].verification;

test('native refresh, reuse, failure, deletion and selected-source verification', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  fs.writeFileSync(path.join(root, 'a.mjs'), "import './b.mjs';\nexport const before = 1;\n");
  fs.writeFileSync(path.join(root, 'b.mjs'), 'export const other = 2;');
  assert.equal(run('refresh').changed, 2);
  const found = run('query', { field: 'name', value: 'before', verify: true });
  assert.equal(found.results.length, 1);
  assert.equal(verification(found), 'verified-selected-source');
  assert.equal(found.results[0].line, 2);
  assert.equal(run('refresh').reused, 2);
  fs.writeFileSync(path.join(root, 'a.mjs'), 'export const after = 1;');
  assert.equal(verification(run('query', { value: 'before', verify: true })), 'stale-or-unavailable');
  assert.equal(run('refresh').changed, 1);
  assert.equal(run('query', { value: 'before' }).results.length, 0);
  // A syntax error indexes what lies outside it and marks the source partial.
  fs.writeFileSync(path.join(root, 'a.mjs'), 'export const {');
  const partial = run('refresh');
  assert.deepEqual([partial.changed, partial.failed, partial.coverage.partialSources], [1, 0, 1]);
  assert.equal(run('query', { value: 'after' }).results.length, 0);
  fs.writeFileSync(path.join(root, 'a.mjs'), Buffer.from([0x65, 0xff]));
  assert.equal(run('refresh').failed, 1);
  fs.writeFileSync(path.join(root, 'a.mjs'), '// empty');
  const clean = run('refresh').coverage;
  assert.deepEqual([clean.failedSources, clean.partialSources], [0, 0]);
  fs.unlinkSync(path.join(root, 'b.mjs'));
  assert.equal(run('refresh').removed, 1);
  assert.equal(run('query', { value: 'other' }).results.length, 0);
  assert.equal(run('status').sources, 1);
});

test('native inventory reaches beyond ten thousand files and a two MiB listing', { skip: !binary || !process.env.CRAFT_EVIDENCE_LARGE_SMOKE }, t => {
  const { root, run } = fixture(t);
  const prefix = 'source-'.padEnd(210, 'x');
  for (let index = 0; index < 10001; index++) fs.writeFileSync(path.join(root, `${prefix}-${String(index).padStart(5, '0')}.mjs`), `export const symbol${index} = ${index};`);
  const result = run('refresh');
  assert.equal(result.files, 10001);
  assert.equal(result.changed, 10001);
  assert.equal(result.coverage.inventoryComplete, true);
  assert.equal(run('query', { value: 'symbol10000' }).results.length, 1);
  assert.equal(run('refresh').reused, 10001);
});

test('explicit members retain identities, independent coverage and cross-member import evidence', { skip: !binary }, t => {
  const left = fixture(t), right = fixture(t);
  const relative = path.relative(left.root, path.join(right.root, 'same.mjs')).split(path.sep).join('/');
  fs.writeFileSync(path.join(left.root, 'same.mjs'), `import '${relative}';\nexport const shared = 1;`);
  fs.writeFileSync(path.join(right.root, 'same.mjs'), 'export const shared = 2;');
  const members = [{ id: 'left', root: left.root }, { id: 'right', root: right.root }, { id: 'absent', root: path.join(left.root, 'missing') }];
  const refreshed = left.run('refresh', { members });
  assert.deepEqual(refreshed.members.map(m => m.state), ['available', 'available', 'unavailable']);
  const found = left.run('query', { members, value: 'shared', verify: true });
  const rows = found.members.slice(0, 2).map(m => m.result.results[0]);
  assert.equal(rows[0].path, rows[1].path);
  assert.notEqual(rows[0].workspaceId, rows[1].workspaceId);
  assert.deepEqual(rows.map(r => r.member), ['left', 'right']);
  const query = selection => left.run('query', { members: selection, field: 'target', value: relative, verify: true }).members[0].result.results[0];
  assert.equal(query(members).resolution.member, 'right');
  assert.equal(query(members).resolution.sourceFreshness, 'verified-selected-source');
  assert.equal(query(members.slice(0, 1)).resolution.state, 'unresolved');
  fs.writeFileSync(path.join(left.root, 'same.mjs'), 'export const changed = 1;');
  assert.equal(query(members).resolution.sourceFreshness, 'stale-or-unavailable');
  fs.unlinkSync(path.join(right.root, 'same.mjs'));
  assert.equal(query(members).resolution.state, 'unresolved');
  assert.throws(() => left.run('refresh', { members: [members[0], members[0]] }), /unique/);
  assert.throws(() => left.run('refresh', { members: [members[0], { id: 'alias', root: left.root }] }), /duplicate member root/);
});

test('native state creation rejects symlinked private directories', { skip: !binary || process.platform === 'win32' }, t => {
  const left = fixture(t), right = fixture(t);
  fs.symlinkSync(right.root, path.join(left.root, '.craft'));
  assert.throws(() => left.run('refresh'), /symlink/);
  assert.equal(fs.existsSync(path.join(right.root, 'state')), false);
});


test('corrupt databases fail without rebuilding or overwriting derived state', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  // The native API owns canonical storage paths (including Windows path prefixes).
  const database = run('backup').backup.slice(0, -'.backup'.length);
  const corrupt = Buffer.from('not a SQLite database');
  fs.writeFileSync(database, corrupt);
  assert.throws(() => run('refresh'), /not a database/);
  assert.deepEqual(fs.readFileSync(database), corrupt);
});


test('backup is a consistent snapshot and rebuild only clears derived evidence', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  fs.writeFileSync(path.join(root, 'a.js'), 'export const saved = 1;');
  run('refresh');
  const before = run('status');
  const snapshot = run('backup');
  assert.equal(snapshot.coverage.generation, before.generation);
  const database = snapshot.backup.slice(0, -'.backup'.length);
  const unrelated = path.join(path.dirname(database), 'session.json');
  fs.writeFileSync(unrelated, 'preserved');
  assert.throws(() => run('backup'), /already exists/);
  assert.equal(run('rebuild').coverage.sources, 0);
  assert.equal(run('query', { value: 'saved' }).results.length, 0);
  assert.equal(fs.readFileSync(unrelated, 'utf8'), 'preserved');
  assert.equal(fs.readFileSync(path.join(root, 'a.js'), 'utf8'), 'export const saved = 1;');
  assert.ok(run('status').generation > before.generation);
  fs.copyFileSync(snapshot.backup, database);
  assert.equal(run('query', { value: 'saved' }).results.length, 1);
  assert.equal(run('status').generation, before.generation);
  assert.equal(run('refresh').reused, 1);
});


test('busy refresh refuses concurrent queries and killed acquisition restarts safely', { skip: !binary }, async t => {
  const { root, run } = fixture(t);
  for (let index = 0; index < 1000; index++) fs.writeFileSync(path.join(root, `${index}.js`), `export const item${index} = ${index};`);
  const database = run('backup').backup.slice(0, -'.backup'.length);
  const child = spawn(binary, [], { stdio: ['pipe', 'pipe', 'pipe'] });
  const exited = once(child, 'exit');
  t.after(() => { if (child.exitCode === null) child.kill('SIGKILL'); });
  child.stdin.end(JSON.stringify({ formatVersion: 1, operation: 'refresh', input: { root } }));
  let busy = false;
  for (let attempt = 0; attempt < 200; attempt++) {
    if (fs.existsSync(database)) {
      try { run('status'); } catch (error) {
        if (/busy/.test(error.message)) { busy = true; break; }
        throw error;
      }
    }
    if (child.exitCode !== null) break;
    await delay(5);
  }
  assert.equal(busy, true, 'observe the native exclusive lock before interrupting');
  child.kill('SIGKILL');
  await exited;
  const partial = run('status');
  assert.equal(partial.inventoryComplete, false);
  const resumed = run('refresh');
  assert.equal(resumed.files, 1000);
  assert.equal(resumed.coverage.inventoryComplete, true);
  assert.equal(run('query', { value: 'item999' }).results.length, 1);
});

test('bounded extraction persists pending work, hides stale facts and advances past failures', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  for (const name of ['a', 'b', 'c']) fs.writeFileSync(path.join(root, `${name}.mjs`), `export const ${name} = 1;`);
  run('refresh');
  // Not UTF-8: no provider can read it, so it fails; a syntax error alone indexes partially.
  fs.writeFileSync(path.join(root, 'a.mjs'), Buffer.from([0x65, 0xff]));
  fs.writeFileSync(path.join(root, 'b.mjs'), 'export const replacement = 2;');
  fs.writeFileSync(path.join(root, 'c.mjs'), 'export const tail = 3;');
  const first = run('refresh', { maxFiles: 1 });
  assert.equal(first.failed, 1);
  assert.equal(first.deferred, 2);
  assert.equal(first.coverage.inventoryComplete, true);
  assert.equal(run('status').pendingSources, 2);
  assert.equal(run('query', { value: 'b' }).results.length, 0);
  const second = run('refresh', { maxFiles: 1 });
  assert.equal(second.changed, 1);
  assert.equal(second.deferred, 1);
  assert.equal(second.coverage.failedSources, 1);
  fs.unlinkSync(path.join(root, 'b.mjs'));
  const third = run('refresh', { maxFiles: 1 });
  assert.equal(third.changed, 1);
  assert.equal(third.removed, 1);
  assert.equal(third.coverage.pendingSources, 0);
  assert.equal(run('query', { value: 'tail' }).results.length, 1);
  assert.equal(run('query', { value: 'replacement' }).results.length, 0);
  for (const maxFiles of [0, -1, 1.5, '2']) assert.throws(() => run('refresh', { maxFiles }), /positive integer/);
});

test('byte batches skip oversized sources, bound failed attempts and resume without stale facts', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  fs.writeFileSync(path.join(root, 'a.mjs'), 'export const old = 1;');
  run('refresh');
  const large = 'export const large = 1;' + ' '.repeat(100);
  const small = 'export const small = 1;';
  fs.writeFileSync(path.join(root, 'a.mjs'), large);
  fs.writeFileSync(path.join(root, 'b.mjs'), small);
  const first = run('refresh', { maxBytes: Buffer.byteLength(small) });
  assert.equal(first.changed, 1);
  assert.equal(first.extractionBytes, Buffer.byteLength(small));
  assert.deepEqual(first.deferredByLimit, { maxBytes: 1 });
  assert.equal(first.bytesScanned, Buffer.byteLength(large + small));
  assert.equal(run('query', { value: 'old' }).results.length, 0);
  assert.equal(run('query', { value: 'small' }).results.length, 1);
  assert.equal(run('refresh', { maxBytes: Buffer.byteLength(large) }).coverage.pendingSources, 0);
  fs.writeFileSync(path.join(root, 'a.mjs'), Buffer.from('export \xff', 'latin1'));
  fs.writeFileSync(path.join(root, 'b.mjs'), 'export const next = 2;');
  const failed = run('refresh', { maxBytes: 8 });
  assert.equal(failed.failed, 1);
  assert.equal(failed.extractionBytes, 8);
  assert.equal(failed.extractionAttempts, 1);
  assert.equal(failed.deferred, 1);
  assert.equal(run('refresh').changed, 1);
});

test('output batches publish complete sources, hide rejected stale facts and retry with larger limits', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  fs.writeFileSync(path.join(root, 'a.mjs'), 'export const old = 1;');
  run('refresh');
  const source = 'export const first = 1; export const second = 2;';
  fs.writeFileSync(path.join(root, 'a.mjs'), source);
  const extracted = JSON.parse(execFileSync(binary, [], { input: JSON.stringify({ formatVersion: 1, operation: 'extract', input: { path: 'a.mjs', source } }), encoding: 'utf8' })).result;
  const size = Buffer.byteLength(JSON.stringify(extracted));
  const rejected = run('refresh', { maxOutputBytes: size - 1 });
  assert.equal(rejected.changed, 0);
  assert.equal(rejected.outputBytes, 0);
  assert.equal(rejected.extractionAttempts, 1);
  assert.deepEqual(rejected.deferredByLimit, { maxOutputBytes: 1 });
  for (const value of ['old', 'first', 'second']) assert.equal(run('query', { value }).results.length, 0);
  const accepted = run('refresh', { maxOutputBytes: size });
  assert.equal(accepted.changed, 1);
  assert.equal(accepted.outputBytes, size);
  assert.equal(accepted.coverage.pendingSources, 0);
  for (const value of ['first', 'second']) assert.equal(run('query', { value }).results.length, 1);
  const reused = run('refresh', { maxBytes: 1, maxOutputBytes: 1 });
  assert.equal(reused.reused, 1);
  assert.equal(reused.extractionAttempts, 0);
  assert.equal(reused.outputBytes, 0);
  fs.writeFileSync(path.join(root, 'b.mjs'), source);
  run('rebuild');
  const batch = run('refresh', { maxOutputBytes: size });
  assert.equal(batch.changed, 1);
  assert.equal(batch.deferred, 1);
  assert.equal(batch.outputBytes, size);
  assert.equal(run('refresh', { maxOutputBytes: size }).coverage.pendingSources, 0);
});

test('budget validation precedes state creation and limits are per member through CLI', { skip: !binary }, t => {
  const left = fixture(t), right = fixture(t);
  const members = [{ id: 'left', root: left.root }, { id: 'right', root: right.root }];
  for (const field of ['maxFiles', 'maxBytes', 'maxOutputBytes', 'maxDurationMs']) {
    for (const value of [0, -1, 1.5, '2', null]) {
      assert.throws(() => left.run('refresh', { [field]: value }), /positive integer/);
      assert.throws(() => left.run('refresh', { members, [field]: value }), /positive integer/);
    }
  }
  assert.equal(fs.existsSync(path.join(left.root, '.craft')), false);
  const source = 'export const item = 1;';
  const bytes = Buffer.byteLength(source);
  for (const { root } of [left, right]) fs.writeFileSync(path.join(root, 'a.js'), source);
  const result = JSON.parse(execFileSync(binary, ['project-evidence', 'refresh', '--enable',
    '--member', `left=${left.root}`, '--member', `right=${right.root}`, '--max-files', '1', '--max-bytes', String(bytes),
    '--max-output-bytes', '1024', '--max-duration-ms', '60000', '--json'], { encoding: 'utf8' }));
  for (const member of result.members) {
    assert.equal(member.result.changed, 1);
    assert.equal(member.result.extractionBytes, bytes);
    assert.equal(member.result.coverage.pendingSources, 0);
  }
});

test('Java syntax callers are cited independently of callee resolution and coexist with JS', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  fs.writeFileSync(path.join(root, 'keep.js'), 'export const kept = 1;');
  const source = 'import example.Schema;\nclass Generator {\n String type(Schema s) { return schema(s); }\n String schema(Schema s) { return "string"; }\n}';
  fs.writeFileSync(path.join(root, 'Generator.java'), source);
  const first = run('refresh');
  assert.equal(first.changed, 2);
  assert.equal(first.coverage.sources, 2);
  const providers = run('version').providers;
  assert.ok(['java-', 'javascript-', 'markdown-'].every(name => providers.some(p => p.startsWith(name))), providers);
  const schema = run('query', { value: 'schema', verify: true, excerpt: true });
  const call = schema.results.find(row => row.kind === 'java:invokes-syntax');
  const declaration = schema.results.find(row => row.kind === 'java:declares-method');
  assert.ok(call && declaration);
  assert.equal(verification(schema, call), 'verified-selected-source');
  assert.equal(call.line, 3);
  // A Java call's target is its shape: receiver, name and the argument types its syntax states.
  assert.equal(call.target, 'schema(?)');
  assert.equal(call.excerpt, 'String type(Schema s) { return schema(s); }');
  // The enclosing declaration is named inline; its ID still resolves on its own.
  assert.deepEqual([call.container.kind, call.container.name, call.container.line], ['java:declares-method', 'type', 3]);
  assert.notEqual(call.container.id, declaration.id);
  const caller = run('query', { field: 'id', value: call.container.id, verify: true }).results[0];
  assert.equal(caller.name, 'type');
  assert.equal(caller.kind, 'java:declares-method');
  assert.equal(caller.path, call.path);
  assert.equal(run('refresh').reused, 2);
  fs.writeFileSync(path.join(root, 'Generator.java'), source.replace('schema(s)', 'replacement(s)'));
  const stale = run('query', { field: 'id', value: call.id, verify: true, excerpt: true });
  assert.equal(verification(stale), 'stale-or-unavailable');
  assert.equal(stale.results[0].excerpt, undefined, 'a changed source gives no excerpt');
  const changed = run('refresh');
  assert.equal(changed.changed, 1);
  assert.equal(changed.reused, 1);
  assert.equal(run('query', { field: 'id', value: call.id }).results.length, 0);
  fs.writeFileSync(path.join(root, 'Generator.java'), Buffer.from('class Generator { \xff }', 'latin1'));
  assert.equal(run('refresh').failed, 1);
  assert.equal(run('query', { value: 'replacement' }).results.length, 0);
  assert.equal(run('query', { value: 'kept' }).results.length, 1);
  fs.unlinkSync(path.join(root, 'Generator.java'));
  assert.equal(run('refresh').removed, 1);
  assert.equal(run('status').failedSources, 0);
  assert.equal(run('status').sources, 1);
});

test('Markdown sections are cited passages with their enclosing section and line span', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  fs.mkdirSync(path.join(root, 'docs'));
  const doc = '# Guide\n\n## Install\nsteps\n\n```sh\n# not a heading\n```\n\n## Use\nrun it\n';
  fs.writeFileSync(path.join(root, 'docs', 'guide.md'), doc);
  assert.equal(run('refresh').changed, 1);
  const outline = run('query', { field: 'path', value: 'docs/guide.md', verify: true });
  assert.deepEqual(outline.results.map(row => [row.name, row.line, row.endLine, row.container?.name]),
    [['Guide', 1, 11, undefined], ['Install', 3, 8, 'Guide'], ['Use', 10, 11, 'Guide']]);
  const install = outline.results[1];
  assert.equal(doc.slice(install.startByte, install.endByte), '## Install\nsteps\n\n```sh\n# not a heading\n```');
  const text = execFileSync(binary, ['project-evidence', 'query', '--enable', '--root', root, '--value', 'Use',
    '--kind', 'md:section', '--excerpt'], { encoding: 'utf8' });
  assert.equal(text, '1 result(s) of kind md:section; stored-snapshot; inventory complete\ndocs/guide.md [verified-selected-source]\n'
    + '  10:1 Use (lines 10-11) in md:section Guide:1\n    | ## Use\n');
  fs.writeFileSync(path.join(root, 'docs', 'guide.md'), doc.replace('## Use', '## Usage'));
  assert.equal(run('query', { value: 'Use', verify: true }).results[0].endLine, undefined, 'a stale source gives no span');
  assert.equal(run('refresh').changed, 1);
  assert.equal(run('query', { value: 'Usage' }).results.length, 1);
});

test('mixed providers share extraction budgets and retire deleted sources together', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  fs.writeFileSync(path.join(root, 'a.java'), 'class A { void one() { two(); } }');
  fs.writeFileSync(path.join(root, 'b.js'), 'export const two = 1;');
  assert.equal(run('refresh', { maxFiles: 1 }).coverage.pendingSources, 1);
  const completed = run('refresh', { maxFiles: 1 });
  assert.equal(completed.reused, 1);
  assert.equal(completed.changed, 1);
  assert.equal(completed.coverage.pendingSources, 0);
  fs.unlinkSync(path.join(root, 'a.java'));
  fs.unlinkSync(path.join(root, 'b.js'));
  const deleted = run('refresh');
  assert.equal(deleted.removed, 2);
  assert.equal(deleted.coverage.sources, 0);
  assert.equal(run('query', { value: 'two' }).results.length, 0);
});

test('consumer exclusions leave sources out, retire stored ones and report scope', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  const config = exclude => {
    fs.mkdirSync(path.join(root, '.craft'), { recursive: true });
    fs.writeFileSync(path.join(root, '.craft/project.json'), JSON.stringify({ formatVersion: 1, evidence: { exclude } }));
  };
  fs.mkdirSync(path.join(root, 'samples/gen'), { recursive: true });
  fs.writeFileSync(path.join(root, 'samples/gen/a.js'), 'export const ping = 1;');
  fs.writeFileSync(path.join(root, 'samplesKept.js'), 'export const ping = 2;');
  fs.writeFileSync(path.join(root, 'main.js'), 'export const ping = 3;');
  assert.deepEqual(run('refresh').coverage.exclusions, []);
  assert.equal(run('query', { value: 'ping' }).results.length, 3);
  // Git lists tracked excluded sources; it does not walk excluded directories for untracked ones.
  execFileSync('git', ['-C', root, 'add', 'samples/gen/a.js']);
  fs.writeFileSync(path.join(root, 'samples/gen/untracked.js'), 'export const ping = 4;');
  config(['samples/']);
  const scoped = run('refresh');
  assert.equal(scoped.excluded, 1);
  assert.equal(scoped.removed, 1);
  assert.deepEqual([scoped.coverage.exclusions, scoped.coverage.excludedSources, scoped.coverage.sources], [['samples'], 1, 2]);
  assert.deepEqual(run('query', { value: 'ping' }).results.map(row => row.path).sort(), ['main.js', 'samplesKept.js']);
  assert.deepEqual(run('query', { value: 'ping' }).coverage.exclusions, ['samples']);
  config([]);
  assert.equal(run('refresh').changed, 2);
  assert.equal(run('status').excludedSources, 0);
  config(['../outside']);
  assert.throws(() => run('refresh'), /project-relative path/);
  assert.equal(run('status').sources, 4);
});

test('a plain workspace folder is walked and its nested repositories listed by their own Git', { skip: !binary }, t => {
  const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-evidence-plain-')));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const run = (operation, input = {}) => nativeRequest(operation, { ...input, root }, { binary });
  const write = (file, text) => { fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true }); fs.writeFileSync(path.join(root, file), text); };
  write('notes/tool.js', 'export const ping = 1;');
  write('api/src/Api.java', 'class Api { void ping() {} }');
  write('api/build.js', 'export const ping = 2;');
  write('api/.gitignore', 'build.js\n');
  write('web/node_modules/dep.js', 'export const ping = 3;');
  execFileSync('git', ['init', '--quiet', path.join(root, 'api')]);
  const first = run('refresh');
  assert.equal(first.changed, 2);
  assert.deepEqual(first.coverage.inventory, { kind: 'filesystem', repositories: ['api'] });
  const found = run('query', { value: 'ping', verify: true });
  assert.deepEqual(found.results.map(row => row.path), ['api/src/Api.java', 'notes/tool.js']);
  assert.deepEqual(Object.values(found.sources).map(source => source.verification), ['verified-selected-source', 'verified-selected-source']);
  assert.deepEqual(found.coverage.inventory.repositories, ['api']);
  assert.equal(run('query', { value: 'ping', under: 'api' }).results.length, 1);
  assert.equal(run('query', { value: 'ping', under: 'notes/tool.js' }).results.length, 1);
  // An excluded directory is not walked, nor a worktree inside it listed.
  write('.craft/project.json', JSON.stringify({ formatVersion: 1, evidence: { exclude: ['api'] } }));
  const pruned = run('refresh');
  assert.deepEqual([pruned.removed, pruned.excluded, pruned.coverage.inventory.repositories], [1, 0, []]);
  write('.craft/project.json', JSON.stringify({ formatVersion: 1 }));
  assert.equal(run('refresh').changed, 1);
  fs.rmSync(path.join(root, 'api'), { recursive: true });
  const removed = run('refresh');
  assert.deepEqual([removed.removed, removed.coverage.inventory.repositories], [1, []]);
});

test('source-scoped queries filter before pagination and preserve exact member-relative paths', { skip: !binary }, t => {
  const { root, run } = fixture(t);
  fs.writeFileSync(path.join(root, 'noise.java'), `class Noise { void run() { ${'ping();'.repeat(210)} } void ping() {} }`);
  fs.writeFileSync(path.join(root, 'selected.java'), 'class Selected { void run() { ping(); ping(); ping(); } void ping() {} }');
  run('refresh');
  const truncated = run('query', { value: 'ping', limit: 200 });
  assert.ok(truncated.continuation);
  assert.deepEqual(truncated.matches.kinds, { 'java:invokes-syntax': 213, 'java:declares-method': 2 });
  assert.deepEqual(truncated.matches.directories, { 'noise.java': 211, 'selected.java': 4 });
  assert.deepEqual(Object.keys(truncated.sources), ['noise.java']);
  const declared = run('query', { value: 'ping', kind: 'java:declares-method' });
  assert.deepEqual(declared.results.map(row => row.path), ['noise.java', 'selected.java']);
  assert.equal(declared.matches, undefined);
  const rows = [];
  let after = '';
  do {
    const result = run('query', { value: 'ping', sourcePath: 'selected.java', limit: 1, after, verify: true });
    assert.equal(result.sourcePath, 'selected.java');
    rows.push(...result.results.map(row => ({ ...row, verification: verification(result, row) })));
    after = result.continuation;
  } while (after);
  assert.equal(rows.length, 4);
  assert.equal(new Set(rows.map(row => row.id)).size, 4);
  assert.ok(rows.every(row => row.path === 'selected.java' && row.verification === 'verified-selected-source'));
  assert.equal(run('query', { value: 'ping', sourcePath: 'absent.java' }).results.length, 0);
  for (const sourcePath of ['../selected.java', '/selected.java', '', null, 7]) {
    assert.throws(() => run('query', { value: 'ping', sourcePath }), /relative source path/);
  }
  const cli = JSON.parse(execFileSync(binary, ['project-evidence', 'query', '--enable',
    '--root', root, '--value', 'ping', '--source', 'selected.java', '--json'], {encoding: 'utf8'}));
  assert.equal(cli.results.length, 4);
  fs.mkdirSync(path.join(root, 'main'));
  fs.writeFileSync(path.join(root, 'main', 'Caller.java'), 'class Caller {\n  void go() {\n    ping();\n  }\n}');
  run('refresh');
  const text = execFileSync(binary, ['project-evidence', 'query', '--enable', '--root', root, '--field', 'target',
    '--value', 'ping()', '--kind', 'java:invokes-syntax', '--under', 'main/', '--excerpt'], { encoding: 'utf8' });
  assert.equal(text, '1 result(s) of kind java:invokes-syntax; stored-snapshot; inventory complete\nmain/Caller.java [verified-selected-source]\n'
    + '  3:5 ping -> ping() in java:declares-method go:2 [by name]\n    | ping();\n');
  const commands = readTelemetry(root).filter(event => event.name === 'cli.command');
  assert.deepEqual(commands.map(event => [event.attributes.command, event.outcome]), [['project-evidence', 'success'], ['project-evidence', 'success']]);
});

test('native refresh records FIFO sources as unavailable without waiting for a writer', { skip: !binary || process.platform === 'win32', timeout: 15000 }, t => {
  const { root, run } = fixture(t);
  const source = path.join(root, 'pipe.mjs');
  fs.writeFileSync(source, 'export const replacedByPipe = 1;');
  execFileSync('git', ['-C', root, 'add', 'pipe.mjs']);
  assert.equal(run('refresh').changed, 1);
  fs.unlinkSync(source);
  execFileSync('mkfifo', [source]);
  // The child deadline keeps this regression bounded even with the old reader.
  const invoke = (operation, input = {}) => nativeRequest(operation, { ...input, root }, { binary, timeoutMs: 3000 });
  assert.equal(verification(invoke('query', { value: 'replacedByPipe', verify: true })), 'stale-or-unavailable');
  assert.equal(invoke('refresh').failed, 1);
  assert.equal(invoke('query', { value: 'replacedByPipe' }).results.length, 0);
  assert.equal(invoke('status').sources, 1);
});

test('configuration data is left unread and searched literally by a key lookup', { skip: !binary }, t => {
  const { root } = fixture(t);
  const write = (file, text) => { fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true }); fs.writeFileSync(path.join(root, file), text); };
  write('tsconfig.json', '{ "compilerOptions": { "strict": true } }\n');
  write('fixtures/big.json', `{ "strict": "${'x'.repeat(70 * 1024)}" }\n`);
  write('web/package-lock.json', '{ "strict": 1 }\n');
  execFileSync('git', ['-C', root, 'add', '-A']);
  const outcome = nativeCommand(['locate', '--root', root, '--key', 'strict', '--json'], { binary });
  assert.equal(outcome.exitCode, 0, outcome.stderr);
  const answer = JSON.parse(outcome.stdout);
  assert.deepEqual(answer.results.map(row => [row.path, row.name, row.target]), [['tsconfig.json', 'compilerOptions.strict', 'true']]);
  assert.deepEqual([answer.route.answeredBy, answer.route.detail.unindexed], ['intelligence+locate', { json: 2 }]);
  assert.deepEqual(answer.gapSearch.matches.map(match => match.path).sort(), ['fixtures/big.json', 'web/package-lock.json']);
  // Neither data file is read into the index.
  assert.equal(nativeRequest('status', { root }, { binary }).sources, 1);
});

test('a call site on an unresolved receiver is cited as real syntax with a name-matched target', { skip: !binary }, t => {
  const { root } = fixture(t);
  const write = (file, text) => { fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true }); fs.writeFileSync(path.join(root, file), text); };
  const locate = args => {
    const outcome = nativeCommand(['locate', '--root', root, ...args], { binary });
    assert.equal(outcome.exitCode, 0, outcome.stderr);
    return outcome.stdout;
  };
  const ask = (...args) => JSON.parse(locate([...args, '--json']));
  // Two same-named declarations, a call on a receiver of neither type and a method reference.
  write('src/A.java', 'class A {\n  void ping() {}\n}\n');
  write('src/B.java', 'class B {\n  void ping() {}\n}\n');
  write('src/C.java', 'class C {\n  void go(Object x, A a) {\n    x.ping();\n    Runnable r = a::ping;\n  }\n}\n');
  execFileSync('git', ['-C', root, 'add', '-A']);
  const kinds = result => result.results.map(row => [row.line, row.kind, row.basis]);
  const callers = ask('--callers', 'ping', '--path', 'src');
  assert.deepEqual([callers.route.reason, callers.route.complete], ['covered', true]);
  // The location is real: the parse found an invocation there. The target is only its name, and
  // a reference stays a reference.
  assert.deepEqual(kinds(callers), [[3, 'java:invokes-syntax', 'name'], [4, 'java:references-syntax', 'name']]);
  assert.equal(callers.results[0].excerpt, 'x.ping();');
  assert.deepEqual(ask('--declaration', 'ping', '--path', 'src').results.map(row => [row.path, row.basis]), [['src/A.java', 'parsed'], ['src/B.java', 'parsed']]);
  const text = locate(['--callers', 'ping', '--path', 'src']);
  assert.match(text, /\n  3:7 java:invokes-syntax ping -> x\.ping\(\) in java:declares-method go:2 \[by name\]\n/);
  assert.match(text, /\n  4:\d+ java:references-syntax ping in java:declares-method go:2 \[by name\]\n/);
  // A truncated page keeps the mark on every row it shows.
  const page = ask('--callers', 'ping', '--path', 'src', '--max-matches', '1');
  assert.deepEqual([kinds(page), typeof page.continuation], [[[3, 'java:invokes-syntax', 'name']], 'string']);
  assert.match(locate(['--callers', 'ping', '--path', 'src', '--max-matches', '1']), /^[^]*1 result\(s\) of 2;[^]*go:2 \[by name\]\n[^]*Continue with --after /);
  // A qualifier does not resolve the receiver.
  assert.match(locate(['--callers', 'A.ping', '--path', 'src']), /qualifier A not resolved, so rows are every match of that name\n/);
  // A damaged source and a language no provider reads are gaps with their reason, searched
  // literally; their matches never become cited call sites.
  write('src/D.java', 'class D {\n  void run(Object y) {\n    y.ping(;\n  }\n');
  write('src/K.kt', 'fun run(x: Any) { x.ping() }\n');
  execFileSync('git', ['-C', root, 'add', '-A']);
  const gaps = ask('--callers', 'ping', '--path', 'src');
  assert.deepEqual([gaps.route.answeredBy, gaps.route.reason, gaps.route.detail],
    ['intelligence+locate', 'gaps-searched', { partial: { count: 1, paths: ['src/D.java'] }, unindexed: { kt: 1 } }]);
  assert.deepEqual(kinds(gaps), kinds(callers));
  assert.deepEqual(gaps.gapSearch.matches.map(match => match.path).sort(), ['src/D.java', 'src/K.kt']);
  assert.match(locate(['--callers', 'ping', '--path', 'src']), /; gaps: partial 1, unindexed kt 1\n/);
});

test('locate routes structural questions to verified evidence only under full scope coverage', { skip: !binary }, t => {
  const { root } = fixture(t);
  const write = (file, text) => { fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true }); fs.writeFileSync(path.join(root, file), text); };
  const config = evidence => write('.craft/project.json', JSON.stringify({ formatVersion: 1, evidence }));
  const locate = args => {
    const outcome = nativeCommand(['locate', '--root', root, ...args], { binary });
    assert.equal(outcome.exitCode, 0, outcome.stderr);
    return outcome.stdout;
  };
  const ask = (...args) => JSON.parse(locate([...args, '--json']));
  write('src/A.java', 'class A {\n void go() {\n  ping();\n }\n void ping() {}\n}\n');
  write('docs/guide.md', '# Guide\n\n## Install\n\ntext\n');
  write('native/lib.kt', 'fun ping() {}\n');
  write('crate/src/lib.rs', 'use crate::net::{self, ping as p};\nfn run() {\n    assert_eq!(net::ping(), ());\n}\n');
  // Turned off per project: literal search, nothing indexed.
  config({ enabled: false });
  const disabled = ask('--callers', 'ping', '--path', 'src');
  assert.deepEqual([disabled.route.answeredBy, disabled.route.reason], ['locate', 'index-disabled']);
  assert.ok(disabled.matches.length > 0);
  assert.equal(fs.existsSync(path.join(root, '.craft/state/intelligence')), false);
  // On by default.
  fs.rmSync(path.join(root, '.craft/project.json'));
  const callers = ask('--callers', 'ping', '--path', 'src');
  assert.deepEqual([callers.route.answeredBy, callers.route.reason], ['intelligence', 'covered']);
  assert.deepEqual(callers.results.map(row => [row.path, row.line, row.container.name]), [['src/A.java', 3, 'go']]);
  assert.equal(callers.sources['src/A.java'].verification, 'verified-selected-source');
  assert.equal(callers.results[0].excerpt, 'ping();');
  assert.equal(callers.route.complete, true);
  // A covered empty answer is an absence within the stated coverage.
  const absent = ask('--callers', 'pong', '--path', 'src');
  assert.deepEqual([absent.results, absent.route.complete], [[], true]);
  assert.match(locate(['--callers', 'pong', '--path', 'src']), /^intelligence \(covered\): callers pong in src\n[^]*No match: absent within this coverage\.\n$/);
  // A source path is a scope of its own.
  const file = ask('--declaration', 'ping', '--path', 'src/A.java');
  assert.deepEqual([file.route.answeredBy, file.results.map(row => row.path), file.route.complete], ['intelligence', ['src/A.java'], true]);
  assert.deepEqual(ask('--outline', 'docs/guide.md').results.map(row => [row.name, row.line, row.endLine]), [['Guide', 1, 5], ['Install', 3, 5]]);
  // Rust calls inside macro arguments and wrapped use-tree leaves are cited structurally.
  const rust = ask('--callers', 'ping', '--path', 'crate');
  assert.deepEqual([rust.route.answeredBy, rust.results.map(row => [row.kind, row.line, row.container.name])],
    ['intelligence', [['rust:invokes-syntax', 3, 'run']]]);
  assert.deepEqual(ask('--imports', 'crate::net::ping', '--path', 'crate').results.map(row => [row.line, row.column]), [[1, 24]]);
  // A qualified name matches the bare name the evidence stores and says the qualifier is
  // unresolved, never a confident absence of the spelled form.
  const qualified = ask('--callers', 'A.ping', '--path', 'src');
  assert.deepEqual([qualified.route.value, qualified.route.name, qualified.route.qualifier, qualified.results.map(row => row.line), qualified.route.complete],
    ['A.ping', 'ping', 'A', [3], true]);
  assert.deepEqual(ask('--callers', 'net::ping', '--path', 'crate').results.map(row => row.line), [3]);
  assert.match(locate(['--callers', 'A.ping', '--path', 'src']), /^intelligence \(covered\): callers A\.ping in src\nmatched by name ping; qualifier A not resolved/);
  assert.deepEqual(ask('--declaration', 'lib::ping', '--path', 'native').gapSearch.matches.map(match => match.path), ['native/lib.kt']);
  // A function passed as a value is a caller beside the calls: a Java method reference and a
  // Rust path in argument position, but not a capitalized path (variant, constant, type).
  write('refs/B.java', 'class B {\n void each(java.util.List<String> xs) {\n  xs.forEach(A::ping);\n }\n}\n');
  write('refs/lib.rs', 'fn wire() {\n    let f = x.map(net::ping);\n    go(Kind::Ping);\n}\n');
  assert.deepEqual(ask('--callers', 'A::ping', '--path', 'refs').results.map(row => [row.path, row.line, row.kind, row.container.name]),
    [['refs/B.java', 3, 'java:references-syntax', 'each'], ['refs/lib.rs', 2, 'rust:references-syntax', 'wire']]);
  assert.deepEqual(ask('--callers', 'Ping', '--path', 'refs').results, []);
  const unnamed = nativeCommand(['locate', '--root', root, '--callers', 'A.', '--path', 'src'], { binary });
  assert.notEqual(unnamed.exitCode, 0);
  assert.match(unnamed.stderr + unnamed.stdout, /qualified value must end in a name/);
  // Kotlin source no provider reads is searched literally beside the index answer.
  const combined = ask('--declaration', 'ping', '--path', 'src', '--path', 'native');
  assert.deepEqual([combined.route.answeredBy, combined.route.reason, combined.route.detail], ['intelligence+locate', 'gaps-searched', { unindexed: { kt: 1 } }]);
  assert.deepEqual(combined.results.map(row => [row.path, row.kind]), [['src/A.java', 'java:declares-method']]);
  assert.deepEqual(combined.gapSearch.matches.map(match => [match.path, match.text]), [['native/lib.kt', 'fun ping() {}']]);
  assert.equal(combined.route.complete, true);
  assert.match(locate(['--declaration', 'ping', '--path', 'src', '--path', 'native']), /; gaps: unindexed kt 1\n[^]*literal search of gap files: 1 match\(es\)\n  native\/lib\.kt:1: fun ping\(\) \{\}\n$/);
  // A gap file the literal search skips leaves an empty answer short of absence: Git's text
  // search names the oversized file as containing the value, but its lines are not read.
  write('scripts/big.kt', `// pong ${'x'.repeat(270 * 1024)}\n`);
  const skipped = ask('--declaration', 'pong', '--path', 'scripts');
  assert.deepEqual([skipped.route.answeredBy, skipped.gapSearch.skipped.oversized, skipped.route.complete], ['intelligence+locate', 1, false]);
  assert.match(locate(['--declaration', 'pong', '--path', 'scripts']), /No match: not proof of absence\.\n$/);
  // An invalid project file is refused even when the index alone would answer.
  write('.craft/project.json', JSON.stringify({ evidence: { enabled: true } }));
  const invalid = nativeCommand(['locate', '--root', root, '--callers', 'ping', '--path', 'src'], { binary });
  assert.deepEqual([invalid.exitCode, /formatVersion/.test(invalid.stderr)], [2, true]);
  // An exclusion inside the scope is named and leaves an empty answer short of absence.
  write('src/vendor/V.java', 'class V { void pong() {} }');
  config({ enabled: true, exclude: ['src/vendor'] });
  const partly = ask('--declaration', 'pong', '--path', 'src');
  assert.deepEqual([partly.route.answeredBy, partly.route.reason, partly.route.detail, partly.results, partly.route.complete],
    ['intelligence', 'covered', { excluded: { count: 1, paths: ['src/vendor'] } }, [], false]);
  assert.match(locate(['--declaration', 'pong', '--path', 'src']), /; gaps: excluded 1\n[^]*No match: not proof of absence\.\n$/);
  assert.equal(ask('--declaration', 'pong', '--path', 'src/A.java').route.complete, true);
  config({ enabled: true, exclude: ['src'] });
  const excluded = ask('--callers', 'ping', '--path', 'src');
  assert.deepEqual([excluded.route.reason, excluded.route.detail], ['scope-excluded', ['src']]);
  for (const args of [['--callers', 'a', '--term', 'b'], ['--section', 'a', '--outline', 'b.md'], ['--callers', 'a', '--max-matches', '0']]) {
    assert.equal(nativeCommand(['locate', '--root', root, ...args], { binary }).exitCode, 2);
  }
  assert.equal(nativeCommand(['route', '--callers', 'a'], { binary }).exitCode, 2);
});
