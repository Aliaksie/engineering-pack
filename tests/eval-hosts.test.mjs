// Copilot, OpenCode and Antigravity in the scenario runner, with stand-ins for the hosts.
import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { antigravityRows, copilotRows, modelsOf, opencodeRows } from '../tooling/lib/host-records.mjs';
import { report, run } from '../tooling/eval-scenario.mjs';
import { audit, readTranscript } from '../tooling/session-audit.mjs';

const HINT = 'Routing hints (no authorization implied; reuse until scope/config changes):\nintent: story';
const ANSWER = 'verdict hold\nopen tax and shipping\nopen refunds';
const jsonl = rows => rows.map(row => `${JSON.stringify(row)}\n`).join('');
const temporary = t => {
  const directory = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-hosts-test-')));
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }));
  return directory;
};
const card = (t, rows) => {
  const file = path.join(temporary(t), 'rows.jsonl');
  fs.writeFileSync(file, jsonl(rows));
  return audit(readTranscript(file), [], null, ['workflow:story-audit']);
};

const COPILOT = [
  { type: 'session.start', data: { sessionId: 's', copilotVersion: '9.9.9', context: { cwd: '/w' } } },
  { type: 'hook.end', data: { hookType: 'userPromptSubmitted', output: { additionalContext: HINT } } },
  { type: 'user.message', data: { content: 'q' } },
  { type: 'session.usage_record', data: { usage: { model: 'm-1', inputTokens: 100, cacheReadTokens: 80, outputTokens: 5 } } },
  { type: 'tool.execution_start', data: { toolCallId: 'a', toolName: 'bash', arguments: { command: 'rg tax specs' } } },
  { type: 'tool.execution_start', data: { toolCallId: 'b', toolName: 'apply_patch', arguments: '*** Begin Patch' } },
  { type: 'tool.execution_complete', data: { toolCallId: 'b', success: false } },
  { type: 'assistant.message', data: { content: ANSWER } },
];

test('a Copilot session gives its model, uncached input, tool calls and the hint its hook showed', t => {
  const { rows, version } = copilotRows(COPILOT), { agent, trace } = card(t, rows);
  assert.deepEqual([version, modelsOf(rows), agent.tokens, agent.modelCalls, agent.toolCalls, agent.searchCommands], ['9.9.9', ['m-1'], { input: 20, cached: 80, output: 5 }, 1, 2, 1]);
  // The patch failed, so no file is known to have changed.
  assert.deepEqual([trace.length, trace[0].intent, trace[0].facts.edits, trace[0].triggered], [1, 'story', 0, false]);
});

test('an OpenCode session counts written cache as input and reads its parts', t => {
  const rows = opencodeRows({ id: 's', cwd: '/w', instructions: [HINT], messages: [{ type: 'user', data: {} },
    { type: 'assistant', data: { model: { id: 'm-1' }, tokens: { input: 10, output: 3, reasoning: 2, cache: { read: 7, write: 4 } }, content: [
      { type: 'tool', name: 'edit', state: { status: 'completed', input: { path: 'a' } } }, { type: 'tool', name: 'later-tool', state: { input: {} } }, { type: 'text', text: ANSWER }] } }] });
  const { agent, trace } = card(t, rows);
  assert.deepEqual([agent.tokens, agent.tools, trace[0].intent, trace[0].facts.edits], [{ input: 14, cached: 7, output: 5 }, { edit: 1, 'later-tool': 1 }, 'story', 1]);
});

const step = (step_index, state, step_type, extra) => ({ event: 'step_update', step_update: { step_index, state, step_type, ...extra } });
const ANTIGRAVITY = [{ event: 'init', conversation_id: 'c', init: { cwd: '/w' } }, step(0, 'DONE', 'user_input'),
  step(1, 'ACTIVE', 'tool', { tool_name: 'run_command', tool_info: { parameters: { CommandLine: 'npm test' } } }),
  step(1, 'DONE', 'tool', { tool_name: 'run_command', tool_info: { parameters: { CommandLine: 'npm test' } } }),
  step(2, 'ACTIVE', 'agent_response', { text_delta: 'verdict ' }), step(2, 'DONE', 'agent_response', { text_delta: 'hold', usage: { input_tokens: 9, cache_read_tokens: 4, output_tokens: 2 } }),
  { event: 'result', result: { conversation_id: 'c', status: 'SUCCESS', response: ANSWER } }];

test('an Antigravity stream counts a tool once and leaves unknown what a hook showed', t => {
  const { agent, trace } = card(t, antigravityRows(ANTIGRAVITY, 'Model (Low)'));
  assert.deepEqual([agent.tokens, agent.tools], [{ input: 9, cached: 4, output: 2 }, { run_command: 1 }]);
  assert.equal(trace[0].triggered, null);
});

// A distribution with the exports of the three hosts, and a stand-in host that notes what it was given.
function setup(t, host, act) {
  const holder = temporary(t), packages = path.join(holder, 'pack'), script = path.join(holder, 'host.mjs'), seen = path.join(holder, 'seen.jsonl');
  const write = (name, text) => { fs.mkdirSync(path.dirname(path.join(packages, name)), { recursive: true }); fs.writeFileSync(path.join(packages, name), text); };
  write('claude/plugins/craft-delivery/support/native-bin/runtime.json', JSON.stringify({ packVersion: '0.0.14', sourceRevision: 'a'.repeat(40),
    artifacts: [{ platform: process.platform, arch: process.arch, sha256: 'b'.repeat(64) }] }));
  write('copilot/.github/hooks/craft.json', '{}');
  write('copilot/packages/craft-delivery/x', '');
  write('opencode/plugin/index.js', '');
  for (const name of ['craft-engineering', 'craft-delivery', 'craft-review', 'craft-stories']) write(`antigravity/plugins/${name}/plugin.json`, '{}');
  fs.writeFileSync(script, `import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
const args = process.argv.slice(2), env = process.env, after = name => args[args.indexOf(name) + 1];
if (args.includes('--version')) { console.log('GitHub Copilot CLI 9.9.9.'); process.exit(0); }
const jsonl = rows => rows.map(row => JSON.stringify(row) + '\\n').join('');
const say = extra => fs.appendFileSync(${JSON.stringify(seen)}, JSON.stringify({ args, status: execFileSync('git', ['status', '--porcelain'], { encoding: 'utf8' }), files: fs.readdirSync('.'), leaked: env.COPILOT_MODEL ?? env.OPENCODE_CONFIG ?? null, unattended: env.CRAFT_UNATTENDED, ...extra }) + '\\n');
${act}
`);
  const before = { COPILOT_MODEL: process.env.COPILOT_MODEL, OPENCODE_CONFIG: process.env.OPENCODE_CONFIG, XDG_DATA_HOME: process.env.XDG_DATA_HOME };
  Object.assign(process.env, { COPILOT_MODEL: 'other', OPENCODE_CONFIG: 'other', XDG_DATA_HOME: path.join(holder, 'login') });
  t.after(() => { for (const [name, value] of Object.entries(before)) if (value === undefined) delete process.env[name]; else process.env[name] = value; });
  const options = { scenario: 'loyalty-approval', host, model: 'm', packages, directory: path.join(holder, 'results'), command: [process.execPath, script] };
  return { holder, options, calls: () => fs.readFileSync(seen, 'utf8').trim().split('\n').map(line => JSON.parse(line)) };
}
// Nothing Craft recorded, so the Craft arm must not count; the other one must be accepted.
const outcome = directory => { const { attempts } = report(directory); assert.match(attempts[1].rejected, /^wrong arm: Craft recorded nothing/); return attempts[0]; };

test('Copilot runs from an empty home with the overlay in the project only with Craft', async t => {
  const { options, calls } = setup(t, 'copilot', `say({ home: env.COPILOT_HOME, empty: fs.readdirSync(env.COPILOT_HOME).length === 0 });
const record = path.join(env.COPILOT_HOME, 'session-state', after('--session-id'));
fs.mkdirSync(record, { recursive: true });
fs.writeFileSync(path.join(record, 'events.jsonl'), jsonl(${JSON.stringify(COPILOT)}));`);
  await run(options);
  const [vanilla, craft] = calls();
  assert.deepEqual([vanilla.files.includes('.github'), craft.files.includes('.github'), craft.files.includes('packages')], [false, true, true]);
  for (const call of [vanilla, craft]) assert.deepEqual([call.empty, call.leaked, call.unattended, call.status, fs.existsSync(call.home)], [true, null, '1', '', false]);
  assert.equal(outcome(options.directory).accepted, true);
});

test('a Copilot build other than the planned one is not counted', async t => {
  const { options } = setup(t, 'copilot', `const record = path.join(env.COPILOT_HOME, 'session-state', after('--session-id'));
fs.mkdirSync(record, { recursive: true });
fs.writeFileSync(path.join(record, 'events.jsonl'), jsonl(${JSON.stringify(COPILOT)}).replace('9.9.9', '9.9.8'));`);
  await run({ ...options, arms: ['vanilla'] });
  assert.match(report(options.directory).attempts[0].rejected, /Copilot 9\.9\.8 ran, not 9\.9\.9/);
});

test('a run the host ended says why in the host\'s words', async t => {
  const said = { copilot: { type: 'session.error', data: { message: 'Model "m" is not available.' } }, opencode: { type: 'error', sessionID: 's', error: { message: 'Free usage limit reached.' } } };
  for (const [host, event] of Object.entries(said)) {
    const { options } = setup(t, host, `process.stdout.write(jsonl([${JSON.stringify(event)}]));\nprocess.exitCode = 1;`);
    await run({ ...options, arms: ['vanilla'] });
    assert.equal(report(options.directory).attempts[0].rejected, `failed: ${(event.data ?? event.error).message}`);
  }
});

test('OpenCode gets the login and Craft in a home of its own, removed afterwards', async t => {
  const { holder, options, calls } = setup(t, 'opencode', `import { DatabaseSync } from 'node:sqlite';
const config = path.join(env.XDG_CONFIG_HOME, 'opencode', 'opencode.json'), data = path.join(env.XDG_DATA_HOME, 'opencode');
say({ home: env.XDG_DATA_HOME, login: fs.existsSync(path.join(data, 'auth.json')), config: fs.existsSync(config) ? JSON.parse(fs.readFileSync(config, 'utf8')) : null });
const store = new DatabaseSync(path.join(data, 'opencode.db'));
store.exec('CREATE TABLE session_message (id, session_id, type, seq, data); CREATE TABLE session_part (message_id, session_id, ordinal, data); CREATE TABLE instruction_entry (session_id, value)');
const message = store.prepare('INSERT INTO session_message VALUES (?, ?, ?, ?, ?)');
message.run('u', 's', 'user', 1, '{}');
message.run('a', 's', 'assistant', 2, JSON.stringify({ model: { id: 'm-1' }, tokens: { input: 1, output: 1 } }));
store.prepare('INSERT INTO session_part VALUES (?, ?, ?, ?)').run('a', 's', 0, JSON.stringify({ type: 'text', text: ${JSON.stringify(ANSWER)} }));
store.close();
console.log(JSON.stringify({ type: 'step_start', sessionID: 's' }));`);
  const login = path.join(holder, 'login', 'opencode', 'auth.json');
  fs.mkdirSync(path.dirname(login), { recursive: true });
  fs.writeFileSync(login, '{"fake":"SECRET-LOGIN"}');
  await run(options);
  const [vanilla, craft] = calls();
  assert.deepEqual([vanilla.login, craft.login, vanilla.leaked, vanilla.config], [true, true, null, null]);
  assert.deepEqual(craft.config, { skills: [path.join(options.packages, 'opencode', 'skills')], plugins: [path.join(options.packages, 'opencode', 'plugin')] });
  for (const call of [vanilla, craft]) assert.equal(fs.existsSync(call.home), false);
  assert.equal(outcome(options.directory).accepted, true);
  for (const name of fs.readdirSync(options.directory, { recursive: true }).map(file => path.join(options.directory, file)).filter(file => fs.statSync(file).isFile())) assert.ok(!fs.readFileSync(name, 'utf8').includes('SECRET-LOGIN'), name);
});

test('Antigravity runs only from a home without Craft and gets it from the project', async t => {
  const { holder, options, calls } = setup(t, 'antigravity', `say({ home: env.HOME, plugins: fs.existsSync('.agents/plugins') ? fs.readdirSync('.agents/plugins').length : 0 });
fs.writeFileSync(after('--log-file'), 'x] Propagating selected model override to backend: label="Model (Low)"\\n');
process.stdout.write(jsonl(${JSON.stringify(ANTIGRAVITY)}));`);
  const used = path.join(holder, 'used'), clean = path.join(holder, 'clean');
  fs.mkdirSync(path.join(used, '.gemini', 'config', 'plugins', 'craft-delivery'), { recursive: true });
  fs.mkdirSync(clean);
  await assert.rejects(run({ ...options, 'host-home': used }), /craft-delivery installed .* pass --host-home/);
  assert.equal(fs.existsSync(options.directory), false, 'nothing was planned or run');
  await assert.rejects(run({ ...options, host: 'copilot', 'host-home': clean }), /--host-home is for antigravity/);
  await run({ ...options, 'host-home': clean });
  assert.deepEqual(calls().map(call => [call.home, call.plugins, call.status]), [[clean, 0, ''], [clean, 4, '']]);
  assert.equal(report(options.directory).model.ran, 'Model (Low)');
  assert.equal(outcome(options.directory).accepted, true);
});
