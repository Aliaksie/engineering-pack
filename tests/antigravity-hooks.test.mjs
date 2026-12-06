import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { registeredHook } from './hook-command.mjs';

// Antigravity runs a plugin's hooks with `sh -c`, or with cmd on Windows, from the plugin folder,
// `PLUGIN_ROOT` set and the payload on stdin. It refuses a tool call on `{}` and ignores a
// failing exit status.
const repo = fileURLToPath(new URL('../', import.meta.url));
const exportRoot = path.join(repo, 'dist', 'antigravity');
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const packages = fs.readdirSync(path.join(exportRoot, 'plugins'));
const { CRAFT_NATIVE_BINARY: binary, ...plain } = process.env;

function project(t, config = { review: { readOnly: true } }) {
  const dir = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'antigravity hooks ')));
  t.after(() => fs.rmSync(dir, { recursive: true, force: true }));
  fs.mkdirSync(path.join(dir, '.git'));
  fs.mkdirSync(path.join(dir, '.craft'));
  fs.writeFileSync(path.join(dir, '.craft/project.json'), JSON.stringify({ formatVersion: 1, ...config }));
  return dir;
}
// The registered command of one package hook, run as the host runs it.
function hook(pkg, name, payload, { env = process.env } = {}) {
  const root = path.join(exportRoot, 'plugins', pkg);
  const [entry] = Object.values(read(path.join(root, 'hooks.json'))[`${pkg}-${name}`]);
  const command = (entry[0].hooks ?? entry)[0].command;
  const [file, args] = process.platform === 'win32' ? ['cmd.exe', ['/d', '/s', '/c', `"${command}"`]] : ['sh', ['-c', command]];
  return spawnSync(file, args, { cwd: root, env: { ...env, PLUGIN_ROOT: root }, input: JSON.stringify(payload), encoding: 'utf8', windowsVerbatimArguments: true });
}
const common = cwd => ({ conversationId: 'conversation-1', cwd, workspacePaths: [cwd], hookEventName: 'PreToolUse', lastUserInput: 'review this change' });
const command = (cwd, line) => ({ ...common(cwd), toolCall: { id: 'call-1', name: 'run_command', args: { CommandLine: line } } });
const answer = result => result.stdout.trim() ? JSON.parse(result.stdout) : null;

test('each package is a native plugin with root hooks and distinct skill names', () => {
  const skills = [];
  for (const pkg of packages) {
    const root = path.join(exportRoot, 'plugins', pkg);
    assert.equal(read(path.join(root, 'plugin.json')).name, pkg);
    // Root AGENTS.md and Markdown workflows are reported as never loaded by the host.
    assert.ok(!fs.existsSync(path.join(root, 'AGENTS.md')) && !fs.existsSync(path.join(root, 'workflows')), pkg);
    assert.ok(fs.existsSync(path.join(root, 'PACKAGE.md')), pkg);
    const declared = read(path.join(repo, 'packages', pkg, 'capability.json')).hooks.length;
    const hookFile = path.join(root, 'hooks.json');
    assert.equal(fs.existsSync(hookFile), declared > 0, pkg);
    const hooks = declared ? read(hookFile) : {};
    for (const [name, events] of Object.entries(hooks)) {
      assert.ok(name.startsWith(`${pkg}-`), name);
      for (const [event, handlers] of Object.entries(events)) {
        const grouped = ['PreToolUse', 'PostToolUse'].includes(event);
        // A shell hook also sees input typed into a running command.
        if (grouped) assert.deepEqual(handlers.map(handler => handler.matcher),
          /--scope shell/.test(handlers[0].hooks[0].command) ? ['run_command', 'manage_task'] : ['*'], name);
        for (const handler of handlers) {
          const run = grouped ? handler.hooks[0] : handler;
          assert.equal(registeredHook(run.command).root, '${PLUGIN_ROOT:-.}');
          assert.ok(!/\bnode\b/.test(run.command), 'hooks need no Node.js');
        }
      }
    }
    skills.push(...fs.readdirSync(path.join(root, 'skills')));
  }
  assert.equal(new Set(skills).size, skills.length);
  assert.ok(skills.includes('craft-review-workflow-review-change') && skills.includes('craft-engineering-workflow-review-change'));
});

test('read-only review refuses publishing in Antigravity format and leaves other calls to the host', t => {
  const dir = project(t);
  const denied = hook('craft-review', 'read-only', command(dir, 'gh pr comment 1 --body hi'));
  assert.equal(denied.status, 0, denied.stderr);
  assert.equal(answer(denied).decision, 'deny');
  assert.match(answer(denied).reason, /read-only review/);
  // `{}` would refuse the call: a call Craft lets through gets no answer at all, and the line
  // of the command meant for the other shell says nothing.
  for (const [pkg, name] of [['craft-review', 'read-only'], ['craft-delivery', 'routing'], ['craft-engineering', 'observe-before-tool']]) {
    const allowed = hook(pkg, name, command(dir, 'git status --short'));
    assert.deepEqual([allowed.status, allowed.stdout, allowed.stderr], [0, '', ''], `${pkg} ${name}`);
  }
  const typed = hook('craft-review', 'read-only', { ...common(dir),
    toolCall: { id: 'call-2', name: 'manage_task', args: { Action: 'send_input', Input: 'gh pr comment 1 --body hi\n', TaskId: 'conversation-1/task-2' } } });
  assert.equal(answer(typed)?.decision, 'deny', typed.stdout + typed.stderr);
  const unread = hook('craft-review', 'read-only', command(dir, `gh pr comment 1 --body ${'x'.repeat(1024 * 1024 + 16)}`));
  assert.equal(unread.status, 0, unread.stderr);
  assert.equal(answer(unread).decision, 'deny');
});

test('context arrives as injected system messages, once per prompt', t => {
  const dir = project(t, { standards: [{ id: 'commits', anchor: 'conventional-commits' }] });
  const started = answer(hook('craft-delivery', 'restore', { ...common(dir), hookEventName: 'SessionStart' }));
  assert.match(started.injectSteps[0].systemMessage.systemMessage, /^Craft session/);
  const prompt = invocation => hook('craft-delivery', 'prompt-routing', { ...common(dir), hookEventName: 'PreInvocation', invocationNum: invocation, initialNumSteps: 1 });
  const first = answer(prompt(0));
  assert.ok(first.injectSteps[0].systemMessage.systemMessage.length > 0, JSON.stringify(first));
  assert.deepEqual(answer(prompt(1)), {});
  const after = hook('craft-delivery', 'milestone', { ...command(dir, 'git status'), hookEventName: 'PostToolUse', error: '' });
  assert.deepEqual([after.status, answer(after)], [0, {}]);
});

test('what an edit finds reaches the model at the next model call, once', t => {
  const dir = project(t, { standards: [{ id: 'changelog', anchor: 'keep-a-changelog' }] });
  const file = path.join(dir, 'CHANGELOG.md');
  fs.writeFileSync(file, '# Changelog\n\n## Next\n\n### Misc\n- x\n');
  const edit = { ...common(dir), toolCall: { id: 'call-3', name: 'edit_file', args: { Path: file, Target: '- x', Replacement: '- y' } } };
  const prompt = invocation => answer(hook('craft-delivery', 'prompt-routing', { ...common(dir), hookEventName: 'PreInvocation', invocationNum: invocation, initialNumSteps: 1 }));
  answer(hook('craft-delivery', 'prompt-routing', { ...common(dir), hookEventName: 'PreInvocation', invocationNum: 0, initialNumSteps: 1, lastUserInput: 'Update the changelog' }));
  // The tool hooks answer as before: nothing before the call, `{}` after it.
  const before = hook('craft-delivery', 'routing', edit);
  assert.deepEqual([before.status, before.stdout], [0, ''], before.stderr);
  const after = hook('craft-delivery', 'milestone', { ...edit, hookEventName: 'PostToolUse', error: '' });
  assert.deepEqual([after.status, answer(after)], [0, {}], after.stderr);
  const next = prompt(1);
  const message = next.injectSteps?.[0]?.systemMessage?.systemMessage ?? '';
  assert.match(message, /changelog/i, JSON.stringify(next));
  assert.match(message, /keep-a-changelog/, JSON.stringify(next));
  assert.deepEqual(prompt(2), {}, 'given once');
});

test('without a bundled runtime, shell policy still refuses and the session says the package is inactive', { skip: !binary && 'needs CRAFT_NATIVE_BINARY to tell the runtime from its absence' }, t => {
  const dir = project(t);
  const denied = hook('craft-review', 'read-only', command(dir, 'gh pr comment 1 --body hi'), { env: plain });
  assert.equal(denied.status, 0, denied.stderr);
  assert.deepEqual(answer(denied), { decision: 'deny', reason: 'Policy could not be evaluated: bundled native runtime unavailable' });
  assert.equal(hook('craft-delivery', 'routing', command(dir, 'git status'), { env: plain }).stdout, '');
  const started = answer(hook('craft-delivery', 'restore', { ...common(dir), hookEventName: 'SessionStart' }, { env: plain }));
  const message = started.injectSteps[0].systemMessage;
  assert.match(message.systemMessage, /^craft-delivery is inactive/);
  assert.match(message.metadata.user_markdown, /^craft-delivery is inactive/);
  assert.ok(!fs.existsSync(path.join(dir, '.craft/state')), 'no runtime ran');
});
