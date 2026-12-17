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

async function opencode(t, directory) {
  const hooks = {}, entries = new Map(), prompts = [], waiting = [], queued = [];
  const ctx = {
    location: { directory },
    tool: { hook: async (name, handler) => { hooks[`tool.${name}`] = handler; } },
    session: {
      hook: async (name, handler) => { hooks[`session.${name}`] = handler; },
      // Subagent sessions name their parent.
      get: async ({ sessionID }) => ({ id: sessionID, ...(sessionID.startsWith('child') ? { parentID: 'ses-1' } : {}) }),
      instructions: { entry: {
        put: async ({ sessionID, key, value }) => { entries.set(`${sessionID} ${key}`, value); },
        remove: async ({ sessionID, key }) => { entries.delete(`${sessionID} ${key}`); },
      } },
      prompt: async request => { prompts.push(request); },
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
  return { hooks, entries, prompts, emit };
}
const shell = command => ({ tool: 'shell', sessionID: 'ses-1', id: 'call-1', input: { command } });

test('the plugin registers at the tool, prompt and compaction hooks', async t => {
  const { hooks } = await opencode(t, project(t));
  assert.deepEqual(Object.keys(hooks).sort(), ['session.compaction', 'session.prompt', 'tool.execute.after', 'tool.execute.before']);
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

test('on a server shared by two directories, each turn end is reviewed only where its session runs', async t => {
  const first = skippedTest(t), second = skippedTest(t);
  const a = await opencode(t, first), b = await opencode(t, second);
  await a.hooks['session.prompt']({ sessionID: 'ses-a', messageID: 'm1', prompt: { text: 'Skip test a', files: [] } });
  await b.hooks['session.prompt']({ sessionID: 'ses-b', messageID: 'm2', prompt: { text: 'Skip test a', files: [] } });
  for (const [{ hooks }, sessionID, dir] of [[a, 'ses-a', first], [b, 'ses-b', second]]) {
    fs.writeFileSync(path.join(dir, 'test/a.test.mjs'), "import test from 'node:test';\ntest.skip('a', () => {});\n");
    await hooks['tool.execute.after']({ tool: 'edit', sessionID, id: 'call-1', status: 'completed',
      input: { path: path.join(dir, 'test/a.test.mjs'), oldString: 'test(', newString: 'test.skip(' },
      result: { output: 'Edit applied.', content: [{ type: 'text', text: 'Edit applied.' }], metadata: {} } });
  }
  // OpenCode sends every session's events to every instance of the plugin.
  const ended = sessionID => { for (const { emit } of [a, b]) emit({ type: 'session.execution.succeeded', data: { sessionID } }); };
  ended('ses-b');
  await settled(() => b.prompts.length === 1, 'the second directory reviews its own session');
  assert.equal(b.prompts[0].sessionID, 'ses-b');
  assert.match(b.prompts[0].text, /skipped-test/);
  ended('ses-a');
  await settled(() => a.prompts.length === 1, 'the first directory reviews its own session');
  assert.equal(a.prompts[0].sessionID, 'ses-a');
  // Neither reviewed the other's session, and each ledger counts one session.
  await new Promise(resolve => setTimeout(resolve, 300));
  assert.deepEqual([a.prompts.length, b.prompts.length], [1, 1]);
  for (const dir of [first, second]) {
    const ledger = JSON.parse(fs.readFileSync(path.join(dir, '.craft/state/ledger.json'), 'utf8'));
    assert.equal(ledger.sessions.length, 1, dir);
  }
});
