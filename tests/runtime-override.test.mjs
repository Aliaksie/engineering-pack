import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { nativeTargets } from '../tooling/native-release.mjs';
import { hookPackage, runHook } from './hook-command.mjs';

// CRAFT_NATIVE_BINARY names a development build that every launcher form runs instead of the
// bundled runtime, and `craft doctor` says so.
const repo = fileURLToPath(new URL('../', import.meta.url));
const windows = process.platform === 'win32';
const current = nativeTargets.find(entry => entry.platform === process.platform && entry.arch === process.arch);
const { CRAFT_NATIVE_BINARY: binary, ...plain } = process.env;
const executable = `craft${windows ? '.exe' : ''}`;
const skip = !current && 'no artifact for this platform';

function scratch(t) {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft runtime override ')));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const project = path.join(dir, 'project');
  fs.mkdirSync(path.join(project, '.craft'), { recursive: true });
  fs.writeFileSync(path.join(project, '.craft/project.json'), JSON.stringify({ formatVersion: 1, review: { readOnly: true } }));
  return { dir, project };
}
function exported(dir, host) {
  // Shell arithmetic in the plugin path must stay literal.
  const root = path.join(dir, `${host} export $((1+1))`);
  fs.cpSync(path.join(repo, 'dist', host), root, { recursive: true, filter: source => path.basename(source) !== 'native-bin' });
  return root;
}
function runtime(file, mode = 0o755) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.copyFileSync(binary, file);
  if (!windows) fs.chmodSync(file, mode);
  return file;
}
const bundled = packageRoot => path.join(packageRoot, 'support/native-bin', current.target, 'native-bin', executable);
const damage = file => { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, 'damaged', { mode: 0o755 }); };
const publish = cwd => JSON.stringify({ session_id: 'S-1', cwd, tool_name: 'Bash', tool_input: { command: 'gh pr comment 1 --body review' } });

// A refusal by the runtime's own policy, or the answer given when no runtime ran.
function outcome(result) {
  const said = `${result.stderr ?? ''}${result.stdout ?? ''}`;
  if (/could not be evaluated: bundled native runtime unavailable/i.test(said)) return 'unavailable';
  return /read-only review|safety policy/.test(said) ? 'ran' : `unexpected ${result.status}: ${said}`;
}

// The registered command strings and the launcher they fall back to, as this platform runs them.
function forms(t) {
  const { dir, project } = scratch(t);
  const claude = hookPackage(exported(dir, 'claude'), 'claude', 'craft-review');
  const codex = hookPackage(exported(dir, 'codex'), 'codex', 'craft-review');
  const registered = (packageRoot, field) => Object.values(JSON.parse(fs.readFileSync(path.join(packageRoot, 'platform-hooks/hooks.json'), 'utf8')).hooks)
    .flat().flatMap(group => group.hooks ?? [group]).find(hook => /--handler review-read-only/.test(hook.command))[field];
  const run = (file, args, env) => spawnSync(file, args, { cwd: project, env, input: publish(project), encoding: 'utf8' });
  const list = [
    { name: windows ? 'cmd launcher' : 'sh launcher', packageRoot: claude, run: env => runHook(claude, 'claude', 'read-only', { cwd: project, env, input: publish(project) }) },
    { name: 'sh hook command', packageRoot: claude,
      run: env => run(windows ? 'bash' : 'sh', ['-c', registered(claude, 'command')], { ...env, CLAUDE_PLUGIN_ROOT: claude }) }
  ];
  if (windows) list.push({ name: 'PowerShell hook command', packageRoot: codex,
    run: env => run('powershell.exe', ['-NoProfile', '-NonInteractive', '-Command', registered(codex, 'commandWindows')], { ...env, PLUGIN_ROOT: codex }) });
  return { dir, list };
}

test('every launcher runs the override instead of the bundled runtime, and never falls back from it', { skip }, t => {
  const { dir, list } = forms(t);
  const override = runtime(path.join(dir, 'override build', executable));
  for (const { name, packageRoot, run } of list) {
    damage(bundled(packageRoot));
    assert.equal(outcome(run({ ...plain, CRAFT_NATIVE_BINARY: override })), 'ran', `${name}: set`);
    runtime(bundled(packageRoot));
    assert.equal(outcome(run(plain)), 'ran', `${name}: unset`);
    assert.equal(outcome(run({ ...plain, CRAFT_NATIVE_BINARY: '' })), 'ran', `${name}: empty`);
    assert.equal(outcome(run({ ...plain, CRAFT_NATIVE_BINARY: path.join(dir, 'gone', executable) })), 'unavailable', `${name}: missing`);
    assert.equal(outcome(run({ ...plain, CRAFT_NATIVE_BINARY: dir })), 'unavailable', `${name}: a directory`);
  }
});

test('an sh form makes a non-executable override executable and runs it', { skip: skip || (windows && 'no executable bit') }, t => {
  const { dir, list } = forms(t);
  for (const { name, run } of list) {
    const override = runtime(path.join(dir, name, executable), 0o644);
    assert.equal(outcome(run({ ...plain, CRAFT_NATIVE_BINARY: override })), 'ran', name);
    assert.ok(fs.statSync(override).mode & 0o100, `${name}: executable bit set`);
  }
});

test('the OpenCode plugin takes the override as the launchers do, except a non-executable one', { skip }, async t => {
  const { dir, project } = scratch(t);
  const root = exported(dir, 'opencode');
  const { default: plugin } = await import(pathToFileURL(path.join(root, 'plugin', 'index.js')));
  const hooks = {};
  const cleanup = await plugin.setup({
    location: { directory: project },
    tool: { hook: async (name, handler) => { hooks[name] = handler; } },
    session: { hook: async () => {} },
    event: { subscribe: async function* () {} },
  });
  t.after(() => cleanup?.());
  const set = value => { if (value === undefined) delete process.env.CRAFT_NATIVE_BINARY; else process.env.CRAFT_NATIVE_BINARY = value; };
  t.after(() => set(binary));
  const refusal = async value => {
    set(value);
    const error = await hooks['execute.before']({ tool: 'shell', sessionID: 'S-1', input: { command: 'gh pr comment 1 --body review' } }).then(() => null, thrown => thrown);
    return outcome({ stderr: error?.message });
  };
  const packages = fs.readdirSync(path.join(root, 'packages')).map(name => path.join(root, 'packages', name))
    .filter(packageRoot => fs.existsSync(path.join(packageRoot, 'support/craft')));
  const override = runtime(path.join(dir, 'override build', executable));
  for (const packageRoot of packages) damage(bundled(packageRoot));
  assert.equal(await refusal(override), 'ran', 'set');
  for (const packageRoot of packages) runtime(bundled(packageRoot));
  assert.equal(await refusal(undefined), 'ran', 'unset');
  assert.equal(await refusal(''), 'ran', 'empty');
  assert.equal(await refusal(path.join(dir, 'gone', executable)), 'unavailable', 'missing');
  assert.equal(await refusal(dir), 'unavailable', 'a directory');
  if (!windows) assert.equal(await refusal(runtime(path.join(dir, 'plain', executable), 0o644)), 'unavailable', 'not executable');
});

test('craft doctor names the override its environment holds', { skip }, t => {
  const { dir, project } = scratch(t);
  const home = path.join(dir, 'home');
  fs.mkdirSync(home);
  const doctor = (value, ...options) => {
    const env = { ...plain, HOME: home, USERPROFILE: home, CLAUDE_CONFIG_DIR: path.join(home, '.claude'), CODEX_HOME: path.join(home, '.codex') };
    if (value !== undefined) env.CRAFT_NATIVE_BINARY = value;
    const result = spawnSync(binary, ['doctor', '--root', project, '--offline', ...options], { env, encoding: 'utf8' });
    assert.equal(result.status, 0, `${result.stdout}${result.stderr}`);
    return result.stdout;
  };
  const row = value => JSON.parse(doctor(value, '--json')).configuration.find(check => check.check === 'runtime-override');
  assert.equal(row(undefined), undefined);
  assert.equal(row(''), undefined);
  assert.doesNotMatch(doctor(undefined), /CRAFT_NATIVE_BINARY/);
  const gone = path.join(dir, 'gone', executable);
  const cases = [[binary, 'runnable', 'unknown'], [gone, 'missing', 'problem'], [dir, 'missing', 'problem'], ['target/craft', 'relative', 'problem']];
  if (!windows) cases.push([runtime(path.join(dir, 'plain', executable), 0o644), 'not-executable', 'problem']);
  for (const [value, file, status] of cases) {
    const found = row(value);
    assert.deepEqual([found?.executable, found?.file, found?.status], [value, file, status]);
    const text = doctor(value);
    assert.ok(text.includes('runtime-override: CRAFT_NATIVE_BINARY is set where doctor runs') && text.includes(value), text);
  }
});
