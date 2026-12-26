#!/usr/bin/env node
// Reruns a scenario of examples/evals on a real host, with Craft and without it:
//   npm run eval:scenario -- list
//   npm run eval:scenario -- run <scenario> --host claude|codex --model <id> --packages <distribution>
//       [--effort <level>] [--arms vanilla,craft] [--attempts <n>] [--directory <results>]
//   npm run eval:scenario -- report <results> [--judge <verdicts.json>] [--out <record.json>] [--json]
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
const SIGN_IN = /^(?:CLAUDE_CONFIG_DIR|CLAUDE_CODE_OAUTH_TOKEN|CLAUDE_CODE_USE_(?:BEDROCK|VERTEX|FOUNDRY)|CODEX_API_KEY)$/;
const SETTING = /^(?:CLAUDE|CRAFT_|CODEX_|GIT_|NODE_TEST_CONTEXT|ANTHROPIC_(?:\w*_)?MODEL)/;
function cleanEnvironment(extra) {
  return { ...Object.fromEntries(Object.entries(process.env).filter(([name]) => SIGN_IN.test(name) || !SETTING.test(name))), ...extra };
}

// `command` is the executable with any leading arguments.
const invoke = ([executable, ...leading], args, options) => spawnSync(executable, [...leading, ...args], { encoding: 'utf8', ...options });

function launch([executable, ...leading], args, { cwd, env, input, output, timeoutMs }) {
  return new Promise((resolve, reject) => {
    const out = fs.createWriteStream(output), child = spawn(executable, [...leading, ...args], { cwd, env, stdio: ['pipe', 'pipe', 'pipe'], detached: process.platform !== 'win32' });
    running.add(child);
    let stderr = '', timedOut = false;
    const timer = setTimeout(() => { timedOut = true; stop(child); child.stdout.destroy(); child.stderr.destroy(); }, timeoutMs);
    const ended = () => { clearTimeout(timer); running.delete(child); };
    child.on('error', error => { ended(); reject(error); });
    child.stdout.pipe(out);
    child.stderr.on('data', data => { stderr = `${stderr}${data}`.slice(-4000); });
    child.stdin.on('error', () => {});
    child.stdin.end(input);
    child.on('close', exitCode => { ended(); out.end(() => resolve({ exitCode, stderr, timedOut })); });
  });
}

const events = file => fs.readFileSync(file, 'utf8').split('\n').flatMap(line => { try { return line.trim() ? [JSON.parse(line)] : []; } catch { return []; } });
const find = (root, matches) => !fs.existsSync(root) ? undefined
  : fs.readdirSync(root, { recursive: true }).map(name => path.join(root, name)).find(file => matches(path.basename(file)));

/** Every text a tool call was given, from a Claude Code session or a Codex rollout. */
function toolInputs(records) {
  const texts = value => typeof value === 'string' ? [value] : value && typeof value === 'object' ? Object.values(value).flatMap(texts) : [];
  return records.flatMap(({ type, message, payload }) => [
    ...(type === 'assistant' && Array.isArray(message?.content) ? message.content.filter(part => part.type === 'tool_use').flatMap(part => texts(part.input)) : []),
    ...(type === 'response_item' && /_call$/.test(payload?.type) ? texts([payload.arguments, payload.input, payload.action]) : []),
  ]);
}

const HOSTS = {
  claude: {
    name: 'Claude Code', command: ['claude'],
    permissions: 'Bash, Read, Grep, Glob, Edit, Write and Skill allowed; project settings only; no MCP servers',
    async attempt({ command, plan, arm, workspace, prompt, directory, packages, timeoutMs }) {
      const session = crypto.randomUUID(), output = path.join(directory, 'events.jsonl');
      const plugins = arm === 'craft' ? PACKAGES.flatMap(name => ['--plugin-dir', path.join(packages, 'claude', 'plugins', name)]) : [];
      const args = ['-p', '--model', plan.model.id, ...(plan.model.effort ? ['--effort', plan.model.effort] : []), '--setting-sources', 'project',
        '--strict-mcp-config', '--session-id', session, '--output-format', 'stream-json', '--verbose', ...plugins,
        '--allowedTools', 'Bash,Read,Grep,Glob,Edit,Write,Skill'];
      const run = await launch(command, args, { cwd: workspace, env: cleanEnvironment(), input: prompt, output, timeoutMs });
      const stream = events(output), last = stream.findLast(event => event.type === 'result');
      const home = process.env.CLAUDE_CONFIG_DIR ?? path.join(os.homedir(), '.claude');
      return { ...run, session, answer: last?.result ?? '', model: stream.find(event => event.subtype === 'init')?.model ?? null, error: last?.is_error ? `the host reported ${last.subtype}` : null,
        models: Object.keys(last?.modelUsage ?? {}).sort(), costUsd: last?.total_cost_usd ?? null,
        plugins: (stream.find(event => event.subtype === 'init')?.plugins ?? []).map(plugin => plugin.name).filter(name => name.startsWith('craft-')),
        transcript: find(path.join(home, 'projects'), name => name === `${session}.jsonl`) };
    },
  },
  codex: {
    name: 'Codex CLI', command: ['codex'],
    permissions: 'workspace-write sandbox; no user configuration; hook trust bypassed with Craft',
    async attempt({ command, plan, arm, workspace, prompt, directory, packages, timeoutMs }) {
      const home = temporary('codex'), output = path.join(directory, 'events.jsonl'), answer = path.join(directory, 'answer.md');
      // The attempt's own home holds a copy of the login only while the attempt runs.
      try {
        const login = path.join(process.env.CODEX_HOME ?? path.join(os.homedir(), '.codex'), 'auth.json');
        if (fs.existsSync(login)) fs.copyFileSync(login, path.join(home, 'auth.json'));
        const env = cleanEnvironment({ CODEX_HOME: home });
        if (arm === 'craft') {
          for (const args of [['marketplace', 'add', packages], ...PACKAGES.map(name => ['add', `${name}@engineering-pack`])]) {
            const child = invoke(command, ['plugin', ...args], { cwd: workspace, env, timeout: 120000 });
            if (child.status !== 0) throw new Error(`codex plugin ${args[0]} failed: ${child.stderr || child.error}`);
          }
        }
        const run = await launch(command, ['exec', '--json', '--skip-git-repo-check', '-C', workspace, '-s', 'workspace-write', '-m', plan.model.id,
          ...(plan.model.effort ? ['--effort', plan.model.effort] : []), ...(arm === 'craft' ? ['--dangerously-bypass-hook-trust'] : []),
          '-o', answer, '-'], { cwd: workspace, env, input: prompt, output, timeoutMs });
        const rollout = find(path.join(home, 'sessions'), name => name.startsWith('rollout-'));
        const transcript = rollout && path.join(directory, 'transcript.jsonl');
        if (rollout) fs.copyFileSync(rollout, transcript);
        const models = rollout ? [...new Set(events(rollout).filter(event => event.type === 'turn_context').map(event => event.payload.model))] : [];
        return { ...run, answer: fs.existsSync(answer) ? fs.readFileSync(answer, 'utf8') : '', error: null, model: models.length === 1 ? models[0] : null, models, costUsd: null, plugins: null, transcript };
      } finally { discard(home); }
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

/** The Craft under test, as its own build inventory names it. */
export function packIdentity(packages) {
  const inventory = path.join(packages, 'claude', 'plugins', 'craft-delivery', 'support', 'native-bin', 'runtime.json');
  if (!fs.existsSync(inventory)) throw new Error(`${packages} is not a distribution with its runtime; see docs/EVALUATION.md`);
  const { packVersion, sourceRevision, artifacts } = readJson(inventory);
  const own = artifacts.find(entry => entry.platform === process.platform && entry.arch === process.arch);
  if (!own) throw new Error(`${packages} holds no runtime for ${process.platform} ${process.arch}`);
  return { version: packVersion, revision: sourceRevision, runtimeSha256: own.sha256, packages: PACKAGES,
    // Craft reads this file in every session and it cannot be left out, so a plan says it was there.
    userSettings: fs.existsSync(path.join(os.homedir(), '.config', 'craft', 'preferences.json')) };
}

export async function run({ scenario: id, host, model, effort = null, packages, arms = ARMS, attempts = 1, directory, command = HOSTS[host]?.command, timeoutMs = TIMEOUT_MS, log = () => {} }) {
  if (!HOSTS[host]) throw new Error(`--host is one of ${Object.keys(HOSTS).join(', ')}`);
  if (!model) throw new Error('--model is required: a result belongs to one model');
  if (!packages) throw new Error('--packages is required: the distribution under test');
  if (!Number.isInteger(attempts) || attempts < 1 || attempts > 20) throw new Error('--attempts is 1 to 20');
  if (!arms.length || arms.some(arm => !ARMS.includes(arm)) || new Set(arms).size !== arms.length) throw new Error(`--arms takes ${ARMS.join(' and ')}`);
  const scenario = loadScenario(repository, id), pack = path.resolve(packages);
  const version = invoke(command, ['--version']);
  if (version.status !== 0) throw new Error(`${command.join(' ')} does not run: ${version.stderr || version.error?.message}`);
  const plan = {
    formatVersion: 1, scenario: id, scenarioDigest: scenario.digest, scorerDigest: scenario.scorerDigest, createdAt: new Date().toISOString(),
    host: { name: HOSTS[host].name, version: /\d+\.\d+\.\d+\S*/.exec(version.stdout)?.[0] ?? version.stdout.trim(), os: `${process.platform} ${process.arch}` },
    model: { id: model, effort }, craft: packIdentity(pack), permissions: HOSTS[host].permissions, arms, attempts,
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
        const before = snapshot(root), started = Date.now();
        const { stderr, transcript, plugins, session, ...outcome } = await HOSTS[host].attempt({ command, plan, arm, workspace: root, prompt: scenario.prompt, directory: own, packages: pack, timeoutMs });
        Object.assign(result, outcome, { seconds: Math.round((Date.now() - started) / 100) / 10, changes: changed(before, snapshot(root)) });
        if (stderr) fs.writeFileSync(path.join(own, 'stderr.txt'), stderr);
        fs.writeFileSync(path.join(own, 'answer.md'), result.answer);
        const read = transcript && readTranscript(transcript), inputs = transcript ? toolInputs(events(transcript)) : [];
        const recorded = read ? sessionEvents(root, session ?? read.session) : [];
        if (recorded.length) writeJson(path.join(own, 'craft-events.json'), recorded);
        const card = read && audit(read, recorded, null, [scenario.expect ?? null]);
        Object.assign(result, { tokens: card?.agent.tokens ?? null, toolCalls: card?.agent.toolCalls ?? null, trace: card?.trace ?? null,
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

export function report(directory, judged) {
  const plan = readJson(path.join(directory, 'plan.json')), scenario = loadScenario(repository, plan.scenario);
  if (judged && !judged.evaluator?.trim()) throw new Error('verdicts need an evaluator: who or what judged');
  const results = Object.fromEntries(plan.arms.flatMap(arm => Array.from({ length: plan.attempts }, (_, index) => `${arm}-${index + 1}`)).flatMap(name => {
    const file = path.join(directory, name, 'result.json');
    return fs.existsSync(file) ? [[name, readJson(file)]] : [];
  }));
  return summarize(scenario, plan, results, judged);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  const [action, target, ...rest] = process.argv.slice(2), options = {};
  process.on('exit', () => { running.forEach(stop); open.forEach(discard); });
  for (const signal of ['SIGINT', 'SIGTERM', 'SIGHUP']) process.on(signal, () => process.exit(130));
  const flags = { run: ['host', 'model', 'effort', 'packages', 'arms', 'attempts', 'directory'], report: ['judge', 'out', 'json'], list: [] }[action];
  try {
    if (!flags || (action !== 'list' && !target)) throw new Error('usage: npm run eval:scenario -- list | run <scenario> --host <host> --model <id> --packages <distribution> | report <results>');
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
    } else if (action === 'run') {
      const results = await run({ ...options, scenario: target, arms: options.arms?.split(','), attempts: options.attempts === undefined ? 1 : Number(options.attempts), log: console.error });
      console.log(`${results}\n\n${markdown(report(results))}`);
    } else {
      const record = report(path.resolve(target), options.judge && readJson(options.judge));
      if (options.out) writeJson(options.out, record);
      console.log(options.json ? JSON.stringify(record, null, 2) : markdown(record));
    }
  } catch (error) { console.error(error.message); process.exitCode = 2; }
}
