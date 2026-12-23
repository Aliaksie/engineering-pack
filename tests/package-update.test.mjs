import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createHash } from 'node:crypto';
import net from 'node:net';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { nativeTargets } from '../tooling/native-release.mjs';
import { packVersion } from '../tooling/version.mjs';
import { hookPackage, runHook } from './hook-command.mjs';

// Packages as a host installs them, each with its own runtime, through what an update does to
// them: several sessions starting at once, files that arrive late or damaged, and no network.
const repo = fileURLToPath(new URL('../', import.meta.url));
const windows = process.platform === 'win32';
const current = nativeTargets.find(entry => entry.platform === process.platform && entry.arch === process.arch);
const { CRAFT_NATIVE_BINARY: binary, CLAUDE_PROJECT_DIR, ...plain } = process.env;
const skip = !current && 'no artifact for this platform';
const executable = `${current?.target}/native-bin/craft${windows ? '.exe' : ''}`;
// A process that hangs fails its own test instead of holding the suite until the job ends.
const timeout = 60_000;
const runtime = root => path.join(root, 'support/native-bin', executable);

// Put a file in place in one step, as an installer that finished with it does.
function place(file, bytes) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(`${file}.new`, bytes, { mode: 0o755 });
  fs.renameSync(`${file}.new`, file);
}
function installed(t, ...names) {
  const scratch = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft package update ')));
  t.after(() => fs.rmSync(scratch, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }));
  const bytes = fs.readFileSync(binary);
  const packages = names.map(name => {
    const root = path.join(scratch, name);
    fs.cpSync(hookPackage(path.join(repo, 'dist/claude'), 'claude', name), root,
      { recursive: true, filter: source => path.basename(source) !== 'native-bin' });
    place(runtime(root), bytes);
    fs.writeFileSync(path.join(root, 'support/native-bin/runtime.json'), JSON.stringify({ formatVersion: 1, packVersion: packVersion(repo),
      artifacts: [{ ...current, executable, sha256: createHash('sha256').update(bytes).digest('hex'), binaryVersion: packVersion(repo) }] }));
    return root;
  });
  const project = path.join(scratch, 'project'), home = path.join(scratch, 'home');
  fs.mkdirSync(path.join(project, 'src'), { recursive: true });
  fs.mkdirSync(home);
  fs.writeFileSync(path.join(project, 'src/total.js'), 'export function orderTotal() { return 1; }\n');
  assert.equal(spawnSync('git', ['init', '-q', project]).status, 0);
  const env = { ...plain, HOME: home, USERPROFILE: home, CRAFT_EVIDENCE_WARM: '0' };
  return { packages, project, env, bytes };
}
const started = session => project => JSON.stringify({ session_id: session, cwd: project, source: 'startup' });
const context = output => JSON.parse(output).hookSpecificOutput.additionalContext;

test('sessions starting at once on a new project all answer and leave readable state', { skip }, async t => {
  const { packages: [root], project, env } = installed(t, 'craft-delivery');
  const args = ['hook', 'claude', 'session-start', '--package', 'craft-delivery', '--handler', 'deliver', '--scope', 'any'];
  const start = session => new Promise((resolve, reject) => {
    const child = spawn(runtime(root), args, { cwd: project, env, timeout });
    let stdout = '', stderr = '';
    child.stdout.on('data', chunk => { stdout += chunk; });
    child.stderr.on('data', chunk => { stderr += chunk; });
    child.on('error', reject);
    child.on('close', status => resolve({ session, status, stdout, stderr }));
    child.stdin.end(started(session)(project));
  });
  const results = await Promise.all(Array.from({ length: 6 }, (_, index) => start(`S-${index}`)));
  for (const { session, status, stdout, stderr } of results) {
    assert.deepEqual([status, stderr], [0, ''], session);
    assert.match(context(stdout), new RegExp(`"id":"${session}"`));
  }
  const state = path.join(project, '.craft/state');
  let read = 0;
  for (const entry of fs.readdirSync(state, { recursive: true })) {
    const file = path.join(state, entry);
    if (entry.endsWith('.json')) JSON.parse(fs.readFileSync(file, 'utf8'));
    else if (entry.endsWith('.jsonl')) fs.readFileSync(file, 'utf8').trim().split('\n').forEach(line => JSON.parse(line));
    else continue;
    read += 1;
  }
  assert.ok(read > 0, 'the sessions left records');
});

test('an update interrupted inside the runtime is said, and finishing it is enough', { skip }, t => {
  const { packages: [root, other], project, env, bytes } = installed(t, 'craft-delivery', 'craft-engineering');
  const hook = (packageRoot, name, input) => {
    const result = runHook(packageRoot, 'claude', name, { cwd: project, env, input, timeout });
    assert.equal(result.status, 0, `${name}: ${result.error ?? result.stderr}`);
    return result.stdout;
  };
  const config = path.join(project, '.craft/project.json');
  fs.mkdirSync(path.dirname(config), { recursive: true });
  fs.writeFileSync(config, '{"formatVersion":1}');
  assert.match(context(hook(root, 'restore', started('S-1')(project))), /"id":"S-1"/);

  // On Windows, bytes without an executable's header: starting a truncated one may wait on an
  // error dialog nobody can close here.
  place(runtime(root), windows ? Buffer.from('damaged') : bytes.subarray(0, 1_000_000));
  assert.match(context(hook(root, 'restore', started('S-2')(project))), /^craft-delivery is inactive/);
  // The package beside it has its own runtime.
  const observed = hook(other, 'observe-session-start', started('S-2')(project));
  assert.doesNotMatch(observed, /inactive/);
  fs.rmSync(root, { recursive: true });
  assert.doesNotMatch(hook(other, 'observe-session-start', started('S-3')(project)), /inactive/);

  fs.cpSync(hookPackage(path.join(repo, 'dist/claude'), 'claude', 'craft-delivery'), root,
    { recursive: true, filter: source => path.basename(source) !== 'native-bin' });
  place(runtime(root), bytes);
  assert.match(context(hook(root, 'restore', started('S-1')(project))), /"id":"S-1"/);
  assert.equal(fs.readFileSync(config, 'utf8'), '{"formatVersion":1}');
});

// A process that may open no socket: macOS' sandbox or a network namespace of its own.
function isolation() {
  const [file, args] = process.platform === 'darwin'
    ? ['/usr/bin/sandbox-exec', ['-p', '(version 1)(allow default)(deny network*)']] : ['unshare', ['-r', '-n']];
  return spawnSync(file, [...args, process.execPath, '-e', '']).status === 0 ? [file, args] : null;
}
const isolated = !windows && !skip && isolation();

test('a session starts and a lookup answers without a network', { skip: !isolated && 'no network isolation here' }, async t => {
  const { packages: [root], project, env } = installed(t, 'craft-delivery');
  const [file, args] = isolated;
  const run = (command, input = '') => {
    const result = spawnSync(file, [...args, ...command], { cwd: project, env, input, timeout, encoding: 'utf8' });
    assert.equal(result.status, 0, `${result.error ?? result.stderr}`);
    return result.stdout;
  };
  // The isolation holds: a listener of this machine is reached outside it and not inside.
  const server = net.createServer().listen(0, '127.0.0.1');
  t.after(() => server.close());
  await new Promise(resolve => { server.once('listening', resolve); });
  const probe = [process.execPath, '-e', `const s = require('net').connect(${server.address().port}, '127.0.0.1');
    s.on('connect', () => { console.log('reached'); s.destroy(); }).on('error', () => { console.log('refused'); });`];
  assert.equal(spawnSync(probe[0], probe.slice(1), { encoding: 'utf8' }).stdout.trim(), 'reached');
  assert.equal(run(probe).trim(), 'refused');
  const before = fs.readdirSync(root, { recursive: true }).sort();
  const craft = path.join(root, 'support/craft');
  const hook = ['hook', 'claude', 'session-start', '--package', 'craft-delivery', '--handler', 'deliver', '--scope', 'any'];
  assert.match(context(run([craft, ...hook], started('S-1')(project))), /"id":"S-1"/);
  run([craft, 'project-evidence', 'refresh', '--enable', '--root', project, '--json']);
  const found = JSON.parse(run([craft, 'project-evidence', 'query', '--enable', '--root', project, '--json', '--value', 'orderTotal']));
  assert.equal(found.results[0].path, 'src/total.js');
  assert.deepEqual(fs.readdirSync(root, { recursive: true }).sort(), before, 'nothing was added to the package');
});
