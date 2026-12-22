import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { execFileSync } from 'node:child_process';

// OpenCode loads Craft's plugin in its own process and calls it at its plugin hooks. Here a
// stand-in for OpenCode's plugin context records what the plugin registers and does, and the
// plugin runs the packages' real hooks.
const repo = fileURLToPath(new URL('../', import.meta.url));
const exportRoot = path.join(repo, 'dist', 'opencode');
const { default: plugin } = await import(pathToFileURL(path.join(exportRoot, 'plugin', 'index.js')));

function project(t, config = { review: { readOnly: true } }) {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'opencode plugin ')));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  fs.mkdirSync(path.join(dir, '.git'));
  fs.mkdirSync(path.join(dir, '.craft'));
  fs.mkdirSync(path.join(dir, 'src'));
  fs.writeFileSync(path.join(dir, 'src/total.mjs'), 'export const total = items => items.reduce((a, b) => a + b, 0);\n');
  fs.writeFileSync(path.join(dir, '.craft/project.json'), JSON.stringify({ formatVersion: 1, ...config }));
  return dir;
}

// `idle: false` stands for a build without the experimental idle hook: registering it throws.
async function opencode(t, directory, { idle = true } = {}) {
  const hooks = {}, entries = new Map(), prompts = [], synthetic = [], waiting = [], queued = [];
  const ctx = {
    location: { directory },
    tool: { hook: async (name, handler) => { hooks[`tool.${name}`] = handler; } },
    session: {
      hook: async (name, handler) => {
        if (name === 'experimental.idle' && !idle) throw new Error('unknown session hook');
        hooks[`session.${name}`] = handler;
      },
      // Subagent sessions name their parent.
      get: async ({ sessionID }) => ({ id: sessionID, ...(sessionID.startsWith('child') ? { parentID: 'ses-1' } : {}) }),
      instructions: { entry: {
        put: async ({ sessionID, key, value }) => { entries.set(`${sessionID} ${key}`, value); },
        remove: async ({ sessionID, key }) => { entries.delete(`${sessionID} ${key}`); },
      } },
      prompt: async request => { prompts.push(request); },
      synthetic: async request => { synthetic.push(request); },
    },
    event: { subscribe: ({ signal }) => ({
      [Symbol.asyncIterator]() { return this; },
      next: () => signal.aborted ? Promise.resolve({ done: true })
        : queued.length ? Promise.resolve({ value: queued.shift(), done: false })
        : new Promise(resolve => { waiting.push(resolve); signal.addEventListener('abort', () => resolve({ done: true })); }),
    }) },
  };
  const cleanup = await plugin.setup(ctx);
  t.after(() => cleanup?.());
  const emit = event => { const next = waiting.shift(); if (next) next({ value: event, done: false }); else queued.push(event); };
  return { hooks, entries, prompts, synthetic, emit };
}
const shell = command => ({ tool: 'shell', sessionID: 'ses-1', id: 'call-1', input: { command } });

test('the plugin registers at the tool, prompt, compaction and idle hooks', async t => {
  const { hooks } = await opencode(t, project(t));
  assert.deepEqual(Object.keys(hooks).sort(),
    ['session.compaction', 'session.experimental.idle', 'session.prompt', 'tool.execute.after', 'tool.execute.before']);
});

test('a session starts at its first prompt; context stays with the session as instructions', async t => {
  const dir = project(t);
  const { hooks, entries } = await opencode(t, dir);
  await hooks['session.prompt']({ sessionID: 'ses-1', messageID: 'm1', prompt: { text: 'Fix the total in src/total.mjs', files: [] } });
  assert.match(entries.get('ses-1 craft-craft-delivery-session-start') ?? '', /Craft session .*"id":"ses-1"/);
  assert.match(entries.get('ses-1 craft-craft-delivery-before-prompt') ?? '', /Craft work intake/);
  // A subagent's session starts as delegated work, not as a prompt of its own.
  await hooks['session.prompt']({ sessionID: 'child-1', messageID: 'm2', prompt: { text: 'Read src/total.mjs', files: [] } });
  assert.ok(![...entries.keys()].some(key => key.startsWith('child-1') && key.endsWith('before-prompt')));
  assert.ok(![...entries.keys()].some(key => key.startsWith('child-1') && key.endsWith('session-start')));
});

test('a refused tool call throws with the reason; an allowed one runs', async t => {
  const dir = project(t);
  fs.writeFileSync(path.join(dir, '.env'), 'TOKEN=1\n');
  const { hooks } = await opencode(t, dir);
  await assert.rejects(hooks['tool.execute.before'](shell('cat .env')), /safety policy keeps `\.env` out of your context/);
  await hooks['tool.execute.before'](shell('git status'));
});

test('context found after an edit is added to the tool result the model reads', async t => {
  const dir = project(t);
  const { hooks } = await opencode(t, dir);
  await hooks['session.prompt']({ sessionID: 'ses-1', messageID: 'm1', prompt: { text: 'Fix the total in src/total.mjs', files: [] } });
  const event = { tool: 'edit', sessionID: 'ses-1', id: 'call-2', status: 'completed', input: { path: 'src/total.mjs', oldString: 'a + b', newString: 'b + a' },
    result: { output: 'Edit applied.', content: [{ type: 'text', text: 'Edit applied.' }], metadata: {} } };
  await hooks['tool.execute.after'](event);
  assert.equal(event.result.content[0].text, 'Edit applied.');
  assert.match(event.result.content.slice(1).map(part => part.text).join('\n'), /Routing hints/);
});

test('without a bundled runtime, shell policy stays closed and the session says the package is inactive', async t => {
  const dir = project(t);
  const binary = process.env.CRAFT_NATIVE_BINARY;
  delete process.env.CRAFT_NATIVE_BINARY;
  t.after(() => { if (binary) process.env.CRAFT_NATIVE_BINARY = binary; });
  const { hooks, entries } = await opencode(t, dir);
  await assert.rejects(hooks['tool.execute.before'](shell('ls')), /Policy could not be evaluated: bundled native runtime unavailable/);
  await hooks['session.prompt']({ sessionID: 'ses-1', messageID: 'm1', prompt: { text: 'hello', files: [] } });
  assert.match(entries.get('ses-1 craft-craft-review-session-start') ?? '', /craft-review is inactive/);
});

// A committed repository with one test. A session that skips it is flagged at its turn end; a
// change already there when the session starts is not that session's.
function skippedTest(t) {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'opencode plugin ')));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  const git = (...args) => execFileSync('git', ['-c', 'user.name=t', '-c', 'user.email=t@example.invalid', ...args], { cwd: dir, stdio: 'ignore' });
  fs.mkdirSync(path.join(dir, 'test'));
  fs.mkdirSync(path.join(dir, '.craft'));
  fs.writeFileSync(path.join(dir, '.craft/project.json'), '{"formatVersion":1}');
  fs.writeFileSync(path.join(dir, '.craft/telemetry.json'), '{"local":false}');
  fs.writeFileSync(path.join(dir, 'test/a.test.mjs'), "import test from 'node:test';\ntest('a', () => {});\n");
  git('init', '-q');
  git('add', '.');
  git('commit', '-qm', 'init');
  return dir;
}

const settled = async (condition, what) => {
  for (let i = 0; i < 200 && !condition(); i++) await new Promise(resolve => setTimeout(resolve, 25));
  assert.ok(condition(), what);
};

// A session that skips the committed test, at its first prompt and one edit.
async function skipping({ hooks }, sessionID, dir) {
  await hooks['session.prompt']({ sessionID, messageID: 'm1', prompt: { text: 'Skip test a', files: [] } });
  fs.writeFileSync(path.join(dir, 'test/a.test.mjs'), "import test from 'node:test';\ntest.skip('a', () => {});\n");
  await hooks['tool.execute.after']({ tool: 'edit', sessionID, id: 'call-1', status: 'completed',
    input: { path: path.join(dir, 'test/a.test.mjs'), oldString: 'test(', newString: 'test.skip(' },
    result: { output: 'Edit applied.', content: [{ type: 'text', text: 'Edit applied.' }], metadata: {} } });
}
const ledger = dir => JSON.parse(fs.readFileSync(path.join(dir, '.craft/state/ledger.json'), 'utf8'));

test('a turn end is reviewed inside the execution, so a run that stops straight after it still gets the review', async t => {
  const dir = skippedTest(t);
  const host = await opencode(t, dir);
  await skipping(host, 'ses-1', dir);
  // A one-shot run stops its server once the idle hook returns: the review is submitted by then,
  // and the session is in the ledger.
  await host.hooks['session.experimental.idle']({ sessionID: 'ses-1', background: [] });
  assert.equal(host.synthetic.length, 1);
  assert.equal(host.synthetic[0].sessionID, 'ses-1');
  assert.match(host.synthetic[0].text, /skipped-test/);
  assert.equal(ledger(dir).sessions.length, 1);
  // The continued turn ends again: no second review, and the event that follows the execution
  // reviews nothing more.
  await host.hooks['session.experimental.idle']({ sessionID: 'ses-1', background: [] });
  host.emit({ type: 'session.execution.succeeded', data: { sessionID: 'ses-1' } });
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.equal(host.synthetic.length, 1);
  assert.equal(host.prompts.length, 0);
  assert.equal(ledger(dir).sessions.length, 1);
});

test('a turn end waits for the session\'s own background work; work of another session does not hold it', async t => {
  const dir = skippedTest(t);
  const host = await opencode(t, dir);
  await skipping(host, 'ses-1', dir);
  await host.hooks['session.experimental.idle']({ sessionID: 'ses-1', background: [{ kind: 'subagent', sessionID: 'ses-1' }] });
  assert.equal(host.synthetic.length, 0);
  await host.hooks['session.experimental.idle']({ sessionID: 'ses-1', background: [{ kind: 'shell', sessionID: 'child-1' }] });
  assert.equal(host.synthetic.length, 1);
});

test('a failing review leaves the execution to end as it would', async t => {
  const dir = skippedTest(t);
  const host = await opencode(t, dir);
  await skipping(host, 'ses-1', dir);
  const binary = process.env.CRAFT_NATIVE_BINARY;
  process.env.CRAFT_NATIVE_BINARY = path.join(dir, 'missing-craft');
  t.after(() => { if (binary) process.env.CRAFT_NATIVE_BINARY = binary; else delete process.env.CRAFT_NATIVE_BINARY; });
  await host.hooks['session.experimental.idle']({ sessionID: 'ses-1', background: [] });
});

test('without the idle hook, the turn end is reviewed at the event that follows the execution', async t => {
  const dir = skippedTest(t);
  const host = await opencode(t, dir, { idle: false });
  assert.ok(!('session.experimental.idle' in host.hooks));
  await skipping(host, 'ses-1', dir);
  host.emit({ type: 'session.execution.succeeded', data: { sessionID: 'ses-1' } });
  await settled(() => host.prompts.length === 1, 'the review is submitted as a prompt');
  assert.match(host.prompts[0].text, /skipped-test/);
});

test('on a server shared by two directories, each turn end is reviewed only where its session runs', async t => {
  const first = skippedTest(t), second = skippedTest(t);
  const a = await opencode(t, first), b = await opencode(t, second);
  await skipping(a, 'ses-a', first);
  await skipping(b, 'ses-b', second);
  // Each instance may hear every session's turn end.
  const ended = async sessionID => { for (const { hooks } of [a, b]) await hooks['session.experimental.idle']({ sessionID, background: [] }); };
  await ended('ses-b');
  assert.deepEqual(b.synthetic.map(request => request.sessionID), ['ses-b']);
  assert.match(b.synthetic[0].text, /skipped-test/);
  await ended('ses-a');
  assert.deepEqual(a.synthetic.map(request => request.sessionID), ['ses-a']);
  assert.deepEqual([a.synthetic.length, b.synthetic.length], [1, 1]);
  for (const dir of [first, second]) assert.equal(ledger(dir).sessions.length, 1, dir);
});
