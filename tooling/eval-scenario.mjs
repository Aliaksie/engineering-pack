#!/usr/bin/env node
// Reruns a scenario of examples/evals on a real host, with Craft and without it:
//   npm run eval:scenario -- list
//   npm run eval:scenario -- run <scenario> --host claude|codex|copilot|opencode|antigravity --model <id> --packages <distribution>
//       [--effort <level>] [--arms vanilla,craft] [--attempts <n>] [--directory <results>] [--approved-hooks <codex home>] [--host-home <antigravity home>]
//   npm run eval:scenario -- report <results> [--judge <verdicts.json>] [--costs <costs.json>] [--out <record.json>] [--json]
//   npm run eval:scenario -- compare <earlier record or folder> <later record or folder> [--json]
// `run` calls a model on your account. It fixes the plan first, then gives every attempt a fresh
// workspace outside this checkout and a session without your own settings, plugins and MCP
// servers. Answers and transcripts stay in the results directory; a record holds counts only.
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { applyStep, resetExample } from './example-reset.mjs';
import { ARMS, changed, loadScenario, markdown, planDigest, requirementResults, snapshot, summarize } from './lib/scenario-score.mjs';
import { antigravityRows, copilotRows, modelsOf, opencodeRows } from './lib/host-records.mjs';
import { compare, comparisonMarkdown } from './lib/scenario-compare.mjs';
import { lastCheck } from './lib/session-actions.mjs';
import { audit, readTranscript, sessionEvents } from './session-audit.mjs';

const repository = fileURLToPath(new URL('../', import.meta.url));
// Craft drops a hint whose package is not installed, so the arm has all four that carry guidance.
const PACKAGES = ['craft-engineering', 'craft-delivery', 'craft-review', 'craft-stories'];
const TIMEOUT_MS = 10 * 60 * 1000;
const readJson = file => JSON.parse(fs.readFileSync(file, 'utf8'));
const writeJson = (file, value) => fs.writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
// Directories of the attempt under way; one of them may hold a copy of a login.
const open = new Set();
const temporary = name => {
  const directory = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), `craft-eval-${name}-`)));
  open.add(directory);
  return directory;
};
// The host under way with everything it started: `codex` is a script around the real program.
const running = new Set();
function stop(child) {
  if (process.platform === 'win32') spawnSync('taskkill', ['/pid', String(child.pid), '/T', '/F'], { stdio: 'ignore' });
  else try { process.kill(-child.pid, 'SIGKILL'); } catch { /* already gone */ }
}
const discard = directory => {
  fs.rmSync(directory, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  open.delete(directory);
};

// The caller's session, Craft, Git and model settings would make two machines run two experiments.
// What signs in stays, or an account without a stored login could not run.
const SIGN_IN = /^(?:CLAUDE_CONFIG_DIR|CLAUDE_CODE_OAUTH_TOKEN|CLAUDE_CODE_USE_(?:BEDROCK|VERTEX|FOUNDRY)|CODEX_API_KEY|COPILOT_GITHUB_TOKEN|OPENCODE_API_KEY)$/;
const SETTING = /^(?:CLAUDE|CRAFT_|CODEX_|COPILOT_|OPENCODE_|GIT_|NODE_TEST_CONTEXT|ANTHROPIC_(?:\w*_)?MODEL)/;
function cleanEnvironment(extra) {
  return { ...Object.fromEntries(Object.entries(process.env).filter(([name]) => SIGN_IN.test(name) || !SETTING.test(name))), ...extra };
}

// `command` is the executable with any leading arguments.
const invoke = ([executable, ...leading], args, options) => spawnSync(executable, [...leading, ...args], { encoding: 'utf8', ...options });

function launch([executable, ...leading], args, { cwd, env, input, output, timeoutMs }) {
  return new Promise((resolve, reject) => {
    const started = Date.now(), out = fs.createWriteStream(output), child = spawn(executable, [...leading, ...args], { cwd, env, stdio: ['pipe', 'pipe', 'pipe'], detached: process.platform !== 'win32' });
    running.add(child);
    let stderr = '', timedOut = false;
    const timer = setTimeout(() => { timedOut = true; stop(child); child.stdout.destroy(); child.stderr.destroy(); }, timeoutMs);
    const ended = () => { clearTimeout(timer); running.delete(child); };
    child.on('error', error => { ended(); reject(error); });
    child.stdout.pipe(out);
    child.stderr.on('data', data => { stderr = `${stderr}${data}`.slice(-4000); });
    child.stdin.on('error', () => {});
    child.stdin.end(input);
    child.on('close', exitCode => { ended(); out.end(() => resolve({ exitCode, stderr, timedOut, seconds: Math.round((Date.now() - started) / 100) / 10 })); });
  });
}

const events = file => fs.readFileSync(file, 'utf8').split('\n').flatMap(line => { try { return line.trim() ? [JSON.parse(line)] : []; } catch { return []; } });
// Why the host itself says a run ended: a usage limit or a model the account does not have.
const hostError = file => { const said = events(file).findLast(event => /^(?:session\.)?error$/.test(event.type)); return said?.data?.message ?? said?.error?.message ?? null; };
const find = (root, matches) => !fs.existsSync(root) ? undefined
  : fs.readdirSync(root, { recursive: true }).map(name => path.join(root, name)).find(file => matches(path.basename(file)));

/** Every text a tool call was given, from a Claude Code session, a Codex rollout or the rows of another host. */
function toolInputs(records) {
  const texts = value => typeof value === 'string' ? [value] : value && typeof value === 'object' ? Object.values(value).flatMap(texts) : [];
  return records.flatMap(({ type, message, payload, input }) => [
    ...(type === 'call' ? texts(input) : []),
    ...(type === 'assistant' && Array.isArray(message?.content) ? message.content.filter(part => part.type === 'tool_use').flatMap(part => texts(part.input)) : []),
    ...(type === 'response_item' && /_call$/.test(payload?.type) ? texts([payload.arguments, payload.input, payload.action]) : []),
  ]);
}

/**
 * The hook approvals a person gave in `/hooks`, as Codex keeps them in its configuration. Codex
 * binds each to the plugin's content, so for any other build they approve nothing.
 */
export function hookApprovals(home) {
  const file = path.join(home, 'config.toml');
  const tables = (fs.existsSync(file) ? fs.readFileSync(file, 'utf8') : '').split(/^(?=\s*\[)/m).filter(table => PACKAGES.some(name => table.trimStart().startsWith(`[hooks.state."${name}@engineering-pack:`)));
  if (!tables.length) throw new Error(`${file} holds no approved hook of Craft: install the packages there and approve them in /hooks`);
  return tables.map(table => table.trimEnd()).join('\n\n');
}

/** An OpenCode session's messages in order and the instructions its plugins gave, from its store. */
export async function storedSession(file, session) {
  const { DatabaseSync } = await import('node:sqlite');
  const store = new DatabaseSync(file, { readOnly: true });
  try {
    // The parts of a message are rows of their own.
    const parts = Map.groupBy(store.prepare('SELECT message_id, data FROM session_part WHERE session_id = ? ORDER BY message_id, ordinal').all(session), row => row.message_id);
    return { messages: store.prepare('SELECT id, type, data FROM session_message WHERE session_id = ? ORDER BY seq').all(session)
      .map(({ id, type, data }) => ({ type, data: { ...JSON.parse(data), content: (parts.get(id) ?? []).map(part => JSON.parse(part.data)) } })),
      instructions: store.prepare('SELECT value FROM instruction_entry WHERE session_id = ?').all(session).map(({ value }) => JSON.parse(value)).filter(value => typeof value === 'string') };
  } finally { store.close(); }
}

/** The packages whose hooks Codex would skip, from the answer of `craft doctor`; no answer is an error. */
export function unapproved({ stdout, stderr, error }) {
  let hosts;
  // Doctor exits 1 for a problem it found, which its answer names.
  try { ({ hosts } = JSON.parse(stdout)); } catch { throw new Error(`craft doctor gave no answer: ${stderr || error}`); }
  const installed = hosts.find(entry => entry.host === 'codex')?.packages ?? [];
  return PACKAGES.filter(name => installed.find(entry => entry.id === `${name}@engineering-pack`)?.checks.find(entry => entry.check === 'approval')?.status !== 'ok');
}

// Craft placed in the project, as a consumer does where the host reads it there. Git leaves it out
// of its status, so the agent sees the same changes in both arms.
function placeInProject(workspace, source, target = '') {
  if (!fs.existsSync(source)) throw new Error(`${source} is missing: the packages hold no export for this host; see docs/EVALUATION.md`);
  const into = path.join(workspace, target), names = target ? [target.split('/')[0]] : fs.readdirSync(source).filter(name => !fs.existsSync(path.join(workspace, name)));
  fs.cpSync(source, into, { recursive: true, force: false });
  const exclude = path.join(workspace, '.git', 'info', 'exclude');
  if (fs.existsSync(path.dirname(path.dirname(exclude)))) {
    fs.mkdirSync(path.dirname(exclude), { recursive: true });
    fs.appendFileSync(exclude, `\n${names.map(name => `/${name}`).join('\n')}\n`);
  }
}
const keepRows = (directory, rows) => {
  const file = path.join(directory, 'transcript.jsonl');
  fs.writeFileSync(file, rows.map(row => `${JSON.stringify(row)}\n`).join(''));
  return file;
};
// The rows of a session and what they say about the model.
const observed = (directory, rows) => { const models = modelsOf(rows); return { transcript: rows.length ? keepRows(directory, rows) : null, models, model: models.length === 1 ? models[0] : null, costUsd: null, plugins: null }; };
// What Claude Code reports for the whole run: the session's transcript lacks the agents it started.
function billed(usage) {
  const models = Object.values(usage ?? {}), sum = name => models.reduce((total, model) => total + (model[name] ?? 0), 0);
  const tokens = { input: sum('inputTokens') + sum('cacheCreationInputTokens'), cached: sum('cacheReadInputTokens'), output: sum('outputTokens') };
  return tokens.input + tokens.cached + tokens.output ? tokens : null;
}
const together = all => all.every(Boolean) ? Object.fromEntries(['input', 'cached', 'output'].map(name => [name, all.every(one => Number.isFinite(one[name])) ? all.reduce((total, one) => total + one[name], 0) : null])) : null;
// Most hosts do not tell Craft that nobody can answer, so the job says so, as docs/ROUTING.md asks: always
// for the hosts added later, and on Claude Code and Codex for a scenario that is about it.
const UNATTENDED = { CRAFT_UNATTENDED: '1' };
const lastSaid = rows => rows.findLast(row => row.type === 'said')?.text ?? '';

const HOSTS = {
  claude: {
    name: 'Claude Code', command: ['claude'],
    permissions: 'Bash, Read, Grep, Glob, Edit, Write and Skill allowed; project settings only; no MCP servers',
    readOnly: 'Read, Grep, Glob and Skill allowed, any other tool refused when called; project settings only; no MCP servers',
    async attempt({ command, plan, arm, workspace, prompt, directory, packages, readOnly, declared, timeoutMs }) {
      const session = crypto.randomUUID(), output = path.join(directory, 'events.jsonl');
      const plugins = arm === 'craft' ? PACKAGES.flatMap(name => ['--plugin-dir', path.join(packages, 'claude', 'plugins', name)]) : [];
      const args = ['-p', '--model', plan.model.id, ...(plan.model.effort ? ['--effort', plan.model.effort] : []), '--setting-sources', 'project',
        '--strict-mcp-config', '--session-id', session, '--output-format', 'stream-json', '--verbose', ...plugins,
        ...(readOnly ? ['--permission-mode', 'dontAsk', '--allowedTools', 'Read,Grep,Glob,Skill'] : ['--allowedTools', 'Bash,Read,Grep,Glob,Edit,Write,Skill'])];
      const run = await launch(command, args, { cwd: workspace, env: cleanEnvironment(declared), input: prompt, output, timeoutMs });
      const stream = events(output), last = stream.findLast(event => event.type === 'result');
      const home = process.env.CLAUDE_CONFIG_DIR ?? path.join(os.homedir(), '.claude');
      return { ...run, session, answer: last?.result ?? '', model: stream.find(event => event.subtype === 'init')?.model ?? null, error: last?.is_error ? `the host reported ${last.subtype}` : null,
        models: Object.keys(last?.modelUsage ?? {}).sort(), tokens: billed(last?.modelUsage), costUsd: last?.total_cost_usd ?? null,
        plugins: (stream.find(event => event.subtype === 'init')?.plugins ?? []).map(plugin => plugin.name).filter(name => name.startsWith('craft-')),
        transcript: find(path.join(home, 'projects'), name => name === `${session}.jsonl`) };
    },
  },
  codex: {
    name: 'Codex CLI', command: ['codex'],
    permissions: 'workspace-write sandbox; no user configuration; hook trust bypassed with Craft',
    approved: 'workspace-write sandbox; no user configuration; only hooks approved in /hooks run',
    async attempt({ command, plan, arm, workspace, prompt, directory, packages, approvals, declared, timeoutMs }) {
      const home = temporary('codex'), output = path.join(directory, 'events.jsonl'), answer = path.join(directory, 'answer.md');
      // The attempt's own home holds a copy of the login only while the attempt runs.
      try {
        const login = path.join(process.env.CODEX_HOME ?? path.join(os.homedir(), '.codex'), 'auth.json');
        if (fs.existsSync(login)) fs.copyFileSync(login, path.join(home, 'auth.json'));
        const env = cleanEnvironment({ CODEX_HOME: home, ...declared });
        if (arm === 'craft') {
          for (const args of [['marketplace', 'add', packages], ...PACKAGES.map(name => ['add', `${name}@engineering-pack`])]) {
            const child = invoke(command, ['plugin', ...args], { cwd: workspace, env, timeout: 120000 });
            if (child.status !== 0) throw new Error(`codex plugin ${args[0]} failed: ${child.stderr || child.error}`);
          }
          if (approvals) {
            fs.appendFileSync(path.join(home, 'config.toml'), `\n${approvals}\n`);
            const skipped = unapproved(invoke([runtime(packages)], ['doctor', '--host', 'codex', '--offline', '--json', '--root', home], { cwd: home, env, timeout: 120000 }));
            if (skipped.length) throw new Error(`Codex would skip hooks of ${skipped.join(', ')}: approve this build in /hooks of the home given`);
          }
        }
        const run = await launch(command, ['exec', '--json', '--skip-git-repo-check', '-C', workspace, '-s', 'workspace-write', '-m', plan.model.id,
          ...(plan.model.effort ? ['--effort', plan.model.effort] : []), ...(arm === 'craft' && !approvals ? ['--dangerously-bypass-hook-trust'] : []),
          '-o', answer, '-'], { cwd: workspace, env, input: prompt, output, timeoutMs });
        // An agent it starts keeps a rollout of its own; the session's is the one of its thread.
        const thread = events(output).find(event => event.type === 'thread.started')?.thread_id ?? '';
        const rollout = find(path.join(home, 'sessions'), name => name.startsWith('rollout-') && name.includes(thread));
        const others = !rollout ? [] : fs.readdirSync(path.join(home, 'sessions'), { recursive: true }).sort().map(name => path.join(home, 'sessions', name))
          .filter(file => path.basename(file).startsWith('rollout-') && file !== rollout);
        for (const [index, file] of others.entries()) fs.copyFileSync(file, path.join(directory, `agent-${index + 1}.jsonl`));
        const tokens = others.length ? together([rollout, ...others].map(file => readTranscript(file).tokens)) : null;
        const transcript = rollout && path.join(directory, 'transcript.jsonl');
        if (rollout) fs.copyFileSync(rollout, transcript);
        const named = files => [...new Set(files.flatMap(file => events(file).filter(event => event.type === 'turn_context').map(event => event.payload.model)))];
        const own = rollout ? named([rollout]) : [], models = rollout ? named([rollout, ...others]) : [];
        return { ...run, answer: fs.existsSync(answer) ? fs.readFileSync(answer, 'utf8') : '', error: null, model: own.length === 1 ? own[0] : null, models, tokens, agents: others.length, costUsd: null, plugins: null, transcript };
      } finally { discard(home); }
    },
  },
  copilot: {
    // Without the flag the command starts a newer build it downloaded, whatever version was asked for.
    name: 'Copilot CLI', command: ['copilot', '--no-auto-update'],
    permissions: 'all tools allowed; no user configuration; the project is trusted',
    install({ workspace, packages }) { placeInProject(workspace, path.join(packages, 'copilot')); },
    async attempt({ command, plan, workspace, prompt, directory, timeoutMs }) {
      const home = temporary('copilot'), session = crypto.randomUUID();
      try {
        const run = await launch(command, ['-p', prompt, '--model', plan.model.id, ...(plan.model.effort ? ['--reasoning-effort', plan.model.effort] : []), '--session-id', session,
          '--output-format', 'json', '--allow-all-tools', '--no-ask-user', '--disable-builtin-mcps'],
        { cwd: workspace, env: cleanEnvironment({ COPILOT_HOME: home, COPILOT_ALLOW_ALL: 'true', ...UNATTENDED }), input: '', output: path.join(directory, 'events.jsonl'), timeoutMs });
        const record = path.join(home, 'session-state', session, 'events.jsonl');
        const ended = hostError(path.join(directory, 'events.jsonl'));
        if (!fs.existsSync(record)) return { ...run, session, answer: '', error: ended ?? 'Copilot kept no record of the session', model: null, models: [], costUsd: null, plugins: null, transcript: null };
        const { rows, version } = copilotRows(events(record));
        return { ...run, session, answer: lastSaid(rows), error: version && version !== plan.host.version ? `Copilot ${version} ran, not ${plan.host.version}` : run.exitCode ? ended : null, ...observed(directory, rows) };
      } finally { discard(home); }
    },
  },
  opencode: {
    name: 'OpenCode', command: ['opencode'],
    permissions: 'permissions approved automatically; no user configuration; its own server, which ends with the turn',
    async attempt({ command, plan, arm, workspace, prompt, directory, packages, timeoutMs }) {
      const home = temporary('opencode'), place = name => path.join(home, name, 'opencode');
      try {
        for (const name of ['config', 'data', 'state', 'cache']) fs.mkdirSync(place(name), { recursive: true });
        const login = path.join(process.env.XDG_DATA_HOME ?? path.join(os.homedir(), '.local', 'share'), 'opencode', 'auth.json');
        if (fs.existsSync(login)) fs.copyFileSync(login, path.join(place('data'), 'auth.json'));
        if (arm === 'craft') {
          const own = path.join(packages, 'opencode');
          if (!fs.existsSync(path.join(own, 'plugin'))) throw new Error(`${own} is missing: the packages hold no export for this host`);
          writeJson(path.join(place('config'), 'opencode.json'), { skills: [path.join(own, 'skills')], plugins: [path.join(own, 'plugin')] });
        }
        const env = cleanEnvironment({ XDG_CONFIG_HOME: path.join(home, 'config'), XDG_DATA_HOME: path.join(home, 'data'), XDG_STATE_HOME: path.join(home, 'state'),
          XDG_CACHE_HOME: path.join(home, 'cache'), OPENCODE_DISABLE_AUTOUPDATE: '1', OPENCODE_DISABLE_CLAUDE_CODE: '1', ...UNATTENDED });
        const output = path.join(directory, 'events.jsonl');
        const run = await launch(command, ['run', '--standalone', '--format', 'json', '--auto', '-m', plan.model.effort ? `${plan.model.id}#${plan.model.effort}` : plan.model.id, prompt],
          { cwd: workspace, env, input: '', output, timeoutMs });
        const session = events(output).find(event => event.sessionID)?.sessionID ?? null, store = path.join(place('data'), 'opencode.db');
        const rows = session && fs.existsSync(store) ? opencodeRows({ id: session, cwd: workspace, ...await storedSession(store, session) }) : [];
        return { ...run, session, answer: lastSaid(rows), error: (run.exitCode ? hostError(output) : null) ?? (rows.length ? null : 'OpenCode kept no record of the session'), ...observed(directory, rows) };
      } finally { discard(home); }
    },
  },
  antigravity: {
    name: 'Antigravity CLI', command: ['agy'],
    permissions: 'all tools allowed; a separate home with a login and no plugins',
    // It has no switch for one session's plugins, so an installed Craft would be in both arms.
    home(given) {
      const home = path.resolve(given ?? os.homedir()), plugins = path.join(home, '.gemini', 'config', 'plugins');
      const present = fs.existsSync(plugins) ? fs.readdirSync(plugins).filter(name => name.startsWith('craft-')) : [];
      if (present.length) throw new Error(`Antigravity has ${present.join(', ')} installed in ${plugins}, so a run without Craft would have it too. Sign in once in an empty home (HOME=<directory> agy) and pass --host-home <directory>`);
      return home;
    },
    install({ workspace, packages }) { for (const name of PACKAGES) placeInProject(workspace, path.join(packages, 'antigravity', 'plugins', name), `.agents/plugins/${name}`); },
    async attempt({ command, plan, workspace, prompt, directory, home, timeoutMs }) {
      const output = path.join(directory, 'events.jsonl'), log = path.join(directory, 'host.log');
      const run = await launch(command, ['--output-format', 'stream-json', '--dangerously-skip-permissions', '--model', plan.model.id, ...(plan.model.effort ? ['--effort', plan.model.effort] : []),
        '--log-file', log, '--print', prompt], { cwd: workspace, env: cleanEnvironment({ HOME: home, USERPROFILE: home, ...UNATTENDED }), input: '', output, timeoutMs });
      const stream = events(output), result = stream.findLast(event => event.event === 'result')?.result;
      // Only its log names the model that was used.
      const model = [...(fs.existsSync(log) ? fs.readFileSync(log, 'utf8') : '').matchAll(/selected model override to backend: label="([^"]+)"/g)].at(-1)?.[1];
      const rows = antigravityRows(stream, model);
      return { ...run, session: result?.conversation_id || null, answer: result?.response ?? '', error: result?.status === 'SUCCESS' ? null : `the host reported ${result?.error ?? 'no result'}`, ...observed(directory, rows) };
    },
  },
};

/** Puts the scenario's starting state in an empty directory. */
export function prepare(scenario, workspace) {
  const { example, apply = [], copy, to = '' } = scenario.start;
  if (example) {
    resetExample(example, workspace);
    for (const step of apply) applyStep(example, workspace, step);
    return;
  }
  const source = path.join(scenario.path, copy);
  const target = path.join(workspace, fs.statSync(source).isDirectory() ? to : path.join(to, path.basename(copy)));
  fs.cpSync(source, target, { recursive: true, filter: file => !['.craft', '.DS_Store'].includes(path.basename(file)) });
  for (const args of [['init', '-q'], ['add', '-A'], ['-c', 'user.name=Craft example', '-c', 'user.email=example@example.test', '-c', 'commit.gpgsign=false',
    '-c', 'core.hooksPath=/dev/null', 'commit', '-qm', 'chore: starting point']]) {
    const child = spawnSync('git', args, { cwd: workspace, encoding: 'utf8', env: cleanEnvironment() });
    if (child.status !== 0) throw new Error(`git ${args[0]} failed: ${child.stderr}`);
  }
}

/**
 * The first place holding an expected outcome that a tool call names, or null: this checkout, the
 * results of the other arm, or a rubric a package ships. The packages under test may be inside.
 */
export function answersNamed(texts, { results, packages }) {
  // One kind of slash: a call may write either, or a doubled one inside a string.
  const plain = text => text.replace(/\\+/g, '/'), home = plain(os.homedir()), pack = plain(packages);
  for (const text of texts) {
    const full = plain(text).replace(/(^|[\s"'=(:])(?:~|\$HOME|\$\{HOME\})(?=\/)/g, (_, before) => before + home);
    const rubric = /craft-\w+\/(?:\d+\.\d+\.\d+[^/]*\/)?evals\b/.exec(full);
    if (rubric) return rubric[0];
    for (const [name, root] of [['the results', plain(results)], ['the checkout', plain(path.resolve(repository))]]) {
      for (let at = full.indexOf(root); at >= 0; at = full.indexOf(root, at + 1)) {
        if (/^[\w.-]/.test(full.slice(at + root.length))) continue;
        if (!full.startsWith(pack, at)) return name;
      }
    }
  }
  return null;
}

// Scoring must work before a model is paid for: a missing JDK, say, shows on the untouched start.
function tryScoring(scenario) {
  const holder = temporary('check'), root = path.join(holder, 'project');
  try {
    fs.mkdirSync(root);
    prepare(scenario, root);
    requirementResults(scenario, { workspace: root, answer: 'Nothing done.', changes: [] });
  } finally { discard(holder); }
}

// The runtime inventory of a distribution, and this machine's entry in it.
const inventoryOf = packages => path.join(packages, 'claude', 'plugins', 'craft-delivery', 'support', 'native-bin', 'runtime.json');
const ownArtifact = ({ artifacts }) => artifacts.find(entry => entry.platform === process.platform && entry.arch === process.arch);
const runtime = packages => path.join(path.dirname(inventoryOf(packages)), ownArtifact(readJson(inventoryOf(packages))).executable);

/** The Craft under test, as its own build inventory names it. */
export function packIdentity(packages) {
  const inventory = inventoryOf(packages);
  if (!fs.existsSync(inventory)) throw new Error(`${packages} is not a distribution with its runtime; see docs/EVALUATION.md`);
  const { packVersion, sourceRevision, artifacts } = readJson(inventory), own = ownArtifact({ artifacts });
  if (!own) throw new Error(`${packages} holds no runtime for ${process.platform} ${process.arch}`);
  return { version: packVersion, revision: sourceRevision, runtimeSha256: own.sha256, packages: PACKAGES,
    // Craft reads this file in every session and it cannot be left out, so a plan says it was there.
    userSettings: fs.existsSync(path.join(os.homedir(), '.config', 'craft', 'preferences.json')) };
}

export async function run({ scenario: id, host, model, effort = null, packages, arms = ARMS, attempts = 1, directory, 'approved-hooks': approvedHooks, 'host-home': hostHome, command = HOSTS[host]?.command, timeoutMs = TIMEOUT_MS, log = () => {} }) {
  if (!HOSTS[host]) throw new Error(`--host is one of ${Object.keys(HOSTS).join(', ')}`);
  if (!model) throw new Error('--model is required: a result belongs to one model');
  if (!packages) throw new Error('--packages is required: the distribution under test');
  if (!Number.isInteger(attempts) || attempts < 1 || attempts > 20) throw new Error('--attempts is 1 to 20');
  if (!arms.length || arms.some(arm => !ARMS.includes(arm)) || new Set(arms).size !== arms.length) throw new Error(`--arms takes ${ARMS.join(' and ')}`);
  if (approvedHooks && host !== 'codex') throw new Error('--approved-hooks is for codex: Claude Code asks for no approval of a plugin\'s hooks');
  if (hostHome && host !== 'antigravity') throw new Error('--host-home is for antigravity: the other hosts get an empty home for every attempt');
  const home = HOSTS[host].home?.(hostHome);
  const approvals = approvedHooks && hookApprovals(path.resolve(approvedHooks));
  const scenario = loadScenario(repository, id), pack = path.resolve(packages), readOnly = scenario.tools === 'read';
  if (readOnly && !HOSTS[host].readOnly) throw new Error(`${id} needs a host that refuses commands; the runner can do that on ${Object.keys(HOSTS).filter(name => HOSTS[name].readOnly).join(', ')}`);
  const version = invoke(command, ['--version']);
  if (version.status !== 0) throw new Error(`${command.join(' ')} does not run: ${version.stderr || version.error?.message}`);
  tryScoring(scenario);
  const plan = {
    formatVersion: 1, scenario: id, scenarioDigest: scenario.digest, scorerDigest: scenario.scorerDigest, createdAt: new Date().toISOString(),
    host: { name: HOSTS[host].name, version: /\d+\.\d+\.\d+(?:[-+][\w.+-]*\w)?/.exec(version.stdout)?.[0] ?? version.stdout.trim(), os: `${process.platform} ${process.arch}` },
    model: { id: model, effort }, craft: packIdentity(pack), permissions: readOnly ? HOSTS[host].readOnly : approvals ? HOSTS[host].approved : HOSTS[host].permissions, arms, attempts,
  };
  const results = path.resolve(directory ?? path.join(repository, '.eval-results', 'scenarios', `${id}-${host}-${plan.createdAt.replace(/[:.]/g, '-')}`));
  if (fs.existsSync(results) && fs.readdirSync(results).length) throw new Error(`${results} is not empty: a plan is run once`);
  fs.mkdirSync(results, { recursive: true });
  // What will be run and how it is scored is on disk before the first answer.
  writeJson(path.join(results, 'plan.json'), plan);
  for (let attempt = 1; attempt <= attempts; attempt++) {
    // Every other attempt starts with the other arm, so neither always runs first.
    for (const arm of attempt % 2 ? arms : [...arms].reverse()) {
      const own = path.join(results, `${arm}-${attempt}`), workspace = temporary('work');
      fs.mkdirSync(own);
      log(`${id}: ${arm} ${attempt} of ${attempts}`);
      const result = { formatVersion: 1, planDigest: planDigest(plan), arm, attempt };
      try {
        const root = path.join(workspace, 'project');
        fs.mkdirSync(root);
        prepare(scenario, root);
        const started = Date.now();
        if (arm === 'craft') HOSTS[host].install?.({ workspace: root, packages: pack });
        const before = snapshot(root);
        const { stderr, transcript, plugins, session, ...outcome } = await HOSTS[host].attempt({ command, plan, arm, workspace: root, prompt: scenario.prompt, directory: own, packages: pack, approvals, home, readOnly, declared: scenario.unattended ? UNATTENDED : {}, timeoutMs });
        // Installing the packages is setup, not the agent's work.
        Object.assign(result, outcome, { setupSeconds: Math.max(0, Math.round((Date.now() - started) / 100 - outcome.seconds * 10) / 10), changes: changed(before, snapshot(root)) });
        if (stderr) fs.writeFileSync(path.join(own, 'stderr.txt'), stderr);
        fs.writeFileSync(path.join(own, 'answer.md'), result.answer);
        const read = transcript && readTranscript(transcript), inputs = transcript ? toolInputs(events(transcript)) : [];
        const recorded = read ? sessionEvents(root, session ?? read.session) : [];
        if (recorded.length) writeJson(path.join(own, 'craft-events.json'), recorded);
        const card = read && audit(read, recorded, null, [scenario.expect ?? null]);
        Object.assign(result, { tokens: outcome.tokens ?? (outcome.agents ? null : card?.agent.tokens ?? null), toolCalls: card?.agent.toolCalls ?? null, trace: card?.trace ?? null,
          afterCompaction: card?.agent.afterCompaction ?? null, lastCheck: read ? lastCheck(read.actions, scenario.check) : null,
          craft: { events: card?.craft.events ?? 0, plugins },
          // Shown guidance is not opened guidance: a tool call names the skill or its reference.
          opened: transcript && scenario.guide ? [scenario.guide].flat().some(name => inputs.some(text => text.includes(name))) : null,
          sawAnswers: answersNamed(inputs, { results, packages: pack }) });
        if (transcript && path.dirname(transcript) !== own) fs.copyFileSync(transcript, path.join(own, 'transcript.jsonl'));
        // The workspace is gone after this attempt, so it is scored now.
        result.requirements = requirementResults(scenario, { workspace: root, answer: result.answer, changes: result.changes });
      } catch (error) { result.error = error.message; result.exitCode ??= null; result.craft ??= { events: 0 }; }
      finally { discard(workspace); }
      writeJson(path.join(own, 'result.json'), result);
    }
  }
  return results;
}

export function report(directory, judged, costs) {
  const plan = readJson(path.join(directory, 'plan.json')), scenario = loadScenario(repository, plan.scenario);
  if (judged && !judged.evaluator?.trim()) throw new Error('verdicts need an evaluator: who or what judged');
  const results = Object.fromEntries(plan.arms.flatMap(arm => Array.from({ length: plan.attempts }, (_, index) => `${arm}-${index + 1}`)).flatMap(name => {
    const file = path.join(directory, name, 'result.json');
    return fs.existsSync(file) ? [[name, readJson(file)]] : [];
  }));
  return summarize(scenario, plan, results, judged, costs);
}

// A record, or every live-run record of a folder.
const recordsAt = place => (fs.statSync(place).isDirectory() ? fs.readdirSync(place).filter(name => name.endsWith('.json')).sort().map(name => path.join(place, name)) : [place])
  .map(readJson).filter(record => !fs.statSync(place).isDirectory() || record.kind === 'live-run');

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  const [action, target, ...rest] = process.argv.slice(2), options = {};
  const later = action === 'compare' ? rest.shift() : null;
  process.on('exit', () => { running.forEach(stop); open.forEach(discard); });
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => process.exit(130));
  const flags = { run: ['host', 'model', 'effort', 'packages', 'arms', 'attempts', 'directory', 'approved-hooks', 'host-home'], report: ['judge', 'costs', 'out', 'json'], compare: ['json'], list: [] }[action];
  try {
    if (!flags || (action !== 'list' && !target) || (action === 'compare' && !later)) throw new Error('usage: npm run eval:scenario -- list | run <scenario> --host <host> --model <id> --packages <distribution> | report <results> | compare <earlier> <later>');
    for (let i = 0; i < rest.length; i++) {
      const name = rest[i].replace(/^--/, '');
      if (!rest[i].startsWith('--') || !flags.includes(name)) throw new Error(`unknown option ${rest[i]}`);
      if (name === 'json') options.json = true;
      else if (rest[i + 1] === undefined || rest[i + 1].startsWith('--')) throw new Error(`--${name} needs a value`);
      else options[name] = rest[++i];
    }
    if (action === 'list') {
      const { scenarios, elsewhere } = readJson(path.join(repository, 'examples', 'evals', 'scenarios.json'));
      for (const { id, question, rubric } of scenarios) console.log(`${id}: ${question}${rubric ? ' (needs a judge)' : ''}`);
      for (const [name, where] of Object.entries(elsewhere)) console.log(`${name}: ${where}`);
    } else if (action === 'compare') {
      const result = compare(recordsAt(target), recordsAt(later));
      console.log(options.json ? JSON.stringify(result, null, 2) : comparisonMarkdown(result));
      if (!result.ok) process.exitCode = 1;
    } else if (action === 'run') {
      const results = await run({ ...options, scenario: target, arms: options.arms?.split(','), attempts: options.attempts === undefined ? 1 : Number(options.attempts), log: console.error });
      console.log(`${results}\n\n${markdown(report(results))}`);
    } else {
      const record = report(path.resolve(target), options.judge && readJson(options.judge), options.costs && readJson(options.costs));
      if (options.out) writeJson(options.out, record);
      console.log(options.json ? JSON.stringify(record, null, 2) : markdown(record));
    }
  } catch (error) { console.error(error.message); process.exitCode = 2; }
}
