import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copy } from '../tooling/export/export.mjs';
import { HOSTS } from '../hosts/registry.mjs';
import { hookPackage, registeredHook, runHook } from './hook-command.mjs';
import { stateFile } from './state.mjs';

const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const events = root => {
  const file = stateFile(root, 'telemetry/events.jsonl');
  return fs.existsSync(file) ? fs.readFileSync(file, 'utf8').trim().split('\n').map(JSON.parse) : [];
};

const BOUNDARIES = ['session-start', 'before-compact', 'after-compact'];

for (const pkg of ['craft-engineering', 'craft-stories', 'craft-review']) for (const host of ['claude', 'codex', 'cursor', 'copilot', 'gemini']) {
  test(`${host}: registered standalone ${pkg} observational hooks record lifecycle without delivery effects`, t => {
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'engineering observation '));
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));
    const output = path.resolve('dist', host);
    const packageRoot = path.join(root, `packages/${pkg}`);
    copy(path.join(output, host === 'claude' ? 'plugins' : 'packages', pkg), packageRoot);
    // Observation must work independently of delivery configuration and sibling packages.
    fs.mkdirSync(path.join(root, '.craft'));
    fs.writeFileSync(path.join(root, '.craft/project.json'), 'INVALID_PROJECT_MARKER');
    let config;
    if (host === 'claude') {
      const manifest = read(path.join(packageRoot, '.claude-plugin/plugin.json'));
      config = read(path.resolve(packageRoot, manifest.hooks));
    } else if (host === 'codex') {
      const manifest = read(path.join(packageRoot, '.codex-plugin/plugin.json'));
      assert.ok(!fs.existsSync(path.join(packageRoot, 'plugin.json')), 'portable manifest would mask native hook discovery');
      config = read(path.resolve(packageRoot, manifest.hooks));
    } else config = read(path.join(output, HOSTS[host].config));
    const definitions = read(path.join(packageRoot, 'source-capability.json')).hooks.filter(hook => hook.handler === 'observe');
    assert.equal(definitions.length, 7);
    for (const definition of definitions) {
      const mapping = HOSTS[host].events[definition.event];
      if (!mapping) continue;
      const handlers = config.hooks[mapping.name].flatMap(group => group.hooks ?? [group]);
      const expected = `hook ${host} ${definition.event} --package ${pkg} --handler observe --scope any`;
      const matches = handlers.filter(handler => {
        const { root: at, args } = registeredHook(handler.command ?? handler.bash);
        return args === expected && (['claude', 'codex'].includes(host) || at === `./packages/${pkg}`);
      });
      assert.equal(matches.length, 1, `${host}: missing or duplicate registration for ${definition.event}`);
      const registration = registeredHook(matches[0].command ?? matches[0].bash);
      // The host shell starts the runtime itself, except Gemini's one command for bash and PowerShell.
      assert.equal(registration.direct, host !== 'gemini');
      if (host === 'copilot') assert.deepEqual(registeredHook(matches[0].powershell), registration);
      if (host === 'codex') assert.deepEqual(registeredHook(matches[0].commandWindows), { ...registration, root: '$env:PLUGIN_ROOT' });
      assert.ok(!/\bnode\b/.test(JSON.stringify(matches[0])), 'hooks need no Node.js');
      const launcher = path.join(registration.root.replace('${CLAUDE_PLUGIN_ROOT}', packageRoot).replace('${PLUGIN_ROOT}', packageRoot)
        .replace(/^\.\/packages\//, `${root}/packages/`), 'support/craft');
      const result = spawnSync(process.platform === 'win32' ? `"${launcher}.cmd"` : launcher, registration.args.split(' '), {
        cwd: root, encoding: 'utf8', shell: process.platform === 'win32', input: JSON.stringify({
          cwd: root, session_id: 'PRIVATE_SESSION_MARKER', tool_name: 'Read',
          prompt: 'PRIVATE_PROMPT_MARKER', tool_input: { file_path: 'PRIVATE_PATH_MARKER' }
        })
      });
      assert.equal(result.status, 0, result.stderr);
      assert.equal(result.stderr, '');
      // Observers grant and add nothing; Cursor alone needs its neutral answer to proceed.
      const neutral = host === 'cursor' && { 'before-tool': { permission: 'allow' }, 'before-prompt': { continue: true } }[definition.event];
      assert.equal(result.stdout, neutral ? `${JSON.stringify(neutral)}\n` : '', 'observation must not emit permission decisions or context');
      // A prompt, tool call or turn end is recorded by the handler acting on it, not by observers.
      const hooks = events(root).filter(event => event.name === 'host.hook');
      if (!BOUNDARIES.includes(definition.event)) {
        assert.ok(hooks.every(hook => hook.attributes.lifecycle !== definition.event), `${definition.event} recorded`);
        continue;
      }
      const hook = hooks.at(-1);
      assert.equal(hook.attributes.lifecycle, definition.event);
      assert.equal(hook.host, host);
      assert.equal(hook.attributes.package, pkg);
      assert.equal(hook.attributes.inputStatus, 'complete');
      assert.equal(hook.outcome, 'success');
    }
    const recorded = events(root);
    assert.equal(recorded.filter(event => event.name === 'host.hook').length,
      definitions.filter(definition => HOSTS[host].events[definition.event] && BOUNDARIES.includes(definition.event)).length);
    assert.ok(recorded.every(event => event.name === 'host.hook'));
    assert.ok(recorded.some(event => typeof event.attributes.contextSupported === 'boolean'));
    assert.ok(!JSON.stringify(recorded).includes('PRIVATE_'));
    assert.ok(!JSON.stringify(recorded).includes('INVALID_PROJECT_MARKER'));
    assert.deepEqual(fs.readdirSync(path.dirname(stateFile(root, 'telemetry/probe.json'))).sort(),
      ['events.jsonl', 'key.json']);
    for (const input of ['INVALID_JSON_MARKER', JSON.stringify({
      cwd: root, sessionId: 'PRIVATE_SESSION_MARKER', toolName: 'write_file',
      toolArgs: { path: 'PRIVATE_PATH_MARKER', content: 'PRIVATE_CONTENT_MARKER'.repeat(50000) }
    })]) {
      const result = runHook(packageRoot, host, 'observe-before-tool', { cwd: root, input });
      assert.equal(result.status, 0, result.stderr);
      // Unreadable input still gets Cursor's neutral answer so the tool call is not blocked.
      assert.equal(result.stdout, host === 'cursor' ? '{"permission":"allow"}\n' : '');
      assert.equal(result.stderr, '');
    }
    const failures = events(root);
    assert.ok(failures.some(event => event.reasonCode === 'INPUT_TOO_LARGE'));
    const oversized = failures.find(event => event.reasonCode === 'INPUT_TOO_LARGE');
    assert.equal(oversized.attributes.package, pkg);
    assert.equal(oversized.attributes.lifecycle, 'before-tool');
    assert.equal(oversized.attributes.inputStatus, 'oversized');
    assert.equal(oversized.attributes.identityScope, 'invocation');
    assert.ok(failures.some(event => event.name === 'host.hook' && event.attributes.inputStatus === 'oversized'
      && event.attributes.identityScope === 'invocation'));
    assert.ok(failures.some(event => event.reasonCode === 'INVALID_INPUT'));
    assert.ok(failures.some(event => event.name === 'host.hook' && event.outcome === 'failure'));
    assert.ok(!JSON.stringify(failures).includes('PRIVATE_'));
    assert.ok(!JSON.stringify(failures).includes('INVALID_JSON_MARKER'));
    fs.writeFileSync(path.join(root, '.craft/telemetry.json'), '{"local":false}');
    const first = definitions[0];
    const before = fs.readFileSync(stateFile(root, 'telemetry/events.jsonl'), 'utf8');
    const off = runHook(packageRoot, host, first.name, { cwd: root, input: JSON.stringify({ cwd: root, session_id: 'PRIVATE_SESSION_MARKER' }) });
    assert.equal(off.status, 0, off.stderr);
    assert.equal(fs.readFileSync(stateFile(root, 'telemetry/events.jsonl'), 'utf8'), before);
  });
}

test('oversized inputs still fail existing policy hooks on every hook-capable adapter', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'policy input bound '));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const input = JSON.stringify({ cwd: root, tool_name: 'Bash', tool_input: { command: 'x'.repeat(1024 * 1024 + 16) } });
  for (const host of ['claude', 'codex', 'cursor', 'copilot', 'gemini']) {
    const result = runHook(hookPackage(path.resolve('dist', host), host, 'craft-review'), host, 'read-only', { cwd: root, input });
    assert.equal(result.status, 1, `${host}: policy input rejection changed`);
    assert.match(result.stderr, /hook input exceeds 1 MiB/);
  }
});

test('guidance-only adapters report unsupported observational hooks without registering them', () => {
  for (const host of ['agents', 'gemini-extension', 'jetbrains']) {
    const output = path.resolve('dist', host);
    for (const report of read(path.join(output, 'adapter-report.json')).packages) {
      if (read(path.resolve('packages', report.package, 'capability.json')).hooks.length) {
        assert.match(report.hooks, /unsupported|guidance/);
      } else {
        assert.equal(report.hooks, 'none');
      }
      assert.ok(report.hookMappings.every(mapping => mapping.supported === false));
      assert.ok(!fs.existsSync(path.join(output, `packages/${report.package}/platform-hooks`)));
      // The launcher runs native tools and the status line; it answers no hook here.
      const launcher = fs.readFileSync(path.join(output, `packages/${report.package}`, report.runtime), 'utf8');
      assert.doesNotMatch(launcher, /^  'hook [a-z]/m, report.package);
    }
  }
});
