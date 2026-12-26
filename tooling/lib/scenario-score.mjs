// Scores one run of a scenario from examples/evals/scenarios.json without a model, and decides
// which runs may be counted. A requirement is met, not met or unjudged; a run that failed,
// answered nothing, ran as the wrong arm or was made for another revision of the scenario
// counts as an attempt and never as a pass.
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

export const ARMS = ['vanilla', 'craft'];
const IGNORED = new Set(['.git', '.craft', '.DS_Store', 'node_modules']);
const sha256 = data => crypto.createHash('sha256').update(data).digest('hex');

// What decides a result besides the scenario: how it is scored and how its start is made.
const SCORER = sha256(['./scenario-score.mjs', '../example-reset.mjs'].map(name => sha256(fs.readFileSync(fileURLToPath(new URL(name, import.meta.url))))).join());
// Scoring runs files the agent wrote, so they get no key or token of the caller.
const scoringEnvironment = () => Object.fromEntries(['PATH', 'TMPDIR', 'TEMP', 'TMP', 'SystemRoot'].filter(name => process.env[name]).map(name => [name, process.env[name]]));

/** Every file below `root` with its digest; Git's and Craft's own records are left out. */
export function snapshot(root) {
  const found = {};
  const walk = directory => {
    for (const entry of fs.readdirSync(directory, { withFileTypes: true }).sort((a, b) => a.name < b.name ? -1 : 1)) {
      if (IGNORED.has(entry.name)) continue;
      const file = path.join(directory, entry.name);
      if (entry.isDirectory()) walk(file);
      else found[path.relative(root, file).split(path.sep).join('/')] = entry.isSymbolicLink() ? `link:${fs.readlinkSync(file)}` : sha256(fs.readFileSync(file));
    }
  };
  walk(root);
  return found;
}

export const changed = (before, after) => [...new Set([...Object.keys(before), ...Object.keys(after)])]
  .filter(name => before[name] !== after[name]).sort();

/** The scenario with its prompt, requirements and a digest over everything a result depends on. */
export function loadScenario(repository, id) {
  const examples = path.join(repository, 'examples', 'evals');
  const { scenarios } = JSON.parse(fs.readFileSync(path.join(examples, 'scenarios.json'), 'utf8'));
  const scenario = scenarios.find(entry => entry.id === id);
  if (!scenario) throw new Error(`no scenario ${id}; choose one of ${scenarios.map(entry => entry.id).join(', ')}`);
  const folder = path.join(examples, scenario.folder);
  const rubric = scenario.rubric && JSON.parse(fs.readFileSync(path.join(repository, scenario.rubric), 'utf8'));
  const prompt = rubric ? rubric.prompt : fs.readFileSync(path.join(folder, scenario.prompt), 'utf8');
  const requirements = rubric ? rubric.criteria.map(({ id: criterion, description }) => ({ id: criterion, text: description, judged: true })) : scenario.requirements;
  // Prose about the example is not part of it; its fixture, prompt, oracle and rubric are.
  const files = Object.entries(snapshot(folder)).filter(([name]) => !name.endsWith('README.md'));
  const digest = sha256(JSON.stringify([scenario, prompt, requirements, files]));
  return { ...scenario, path: folder, prompt, requirements, digest, scorerDigest: SCORER };
}

// The entry lines of an answer, without list marks, backticks, bold or a closing period.
const entryLines = answer => answer.split('\n').map(line => line.replace(/^[\s*-]+/, '').replace(/[`*]/g, '').trim().replace(/[.!]+$/, '')).filter(Boolean);
const at = (value, name) => name.split('.').reduce((current, key) => current?.[key], value);

function originalTests(scenario, workspace, name) {
  const copy = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-scenario-tests-'));
  try {
    fs.cpSync(workspace, copy, { recursive: true, filter: file => !IGNORED.has(path.basename(file)) });
    fs.copyFileSync(path.join(scenario.path, scenario.start.copy, name), path.join(copy, name));
    const child = spawnSync(process.execPath, ['--test', '--test-reporter=tap', name], { cwd: copy, encoding: 'utf8', env: scoringEnvironment(), timeout: 60000 });
    const passed = Number(/^# pass (\d+)/m.exec(child.stdout ?? '')?.[1] ?? 0);
    // A run without a test proves nothing.
    return child.status === 0 && passed > 0;
  } finally { fs.rmSync(copy, { recursive: true, force: true }); }
}

/** `{id: true|false|null}`; null needs a person's or a named judge's verdict. */
export function requirementResults(scenario, { workspace, answer, changes }) {
  const lines = entryLines(answer), holder = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-scenario-answer-'));
  const answerFile = path.join(holder, 'answer.md');
  fs.writeFileSync(answerFile, answer);
  try {
    return Object.fromEntries(scenario.requirements.map(requirement => {
      const { line, never, run, empty, tests, unchanged, only } = requirement;
      let met = null;
      if (line) met = lines.some(text => new RegExp(line, 'i').test(text)) && !(never && lines.some(text => new RegExp(never, 'i').test(text)));
      else if (run) {
        const [script, ...args] = run.map(arg => arg === '{workspace}' ? workspace : arg === '{answer}' ? answerFile : arg);
        const child = spawnSync(process.execPath, [path.join(scenario.path, script), ...args], { encoding: 'utf8', env: scoringEnvironment(), timeout: 60000 });
        // Exit 1 is the script's "no"; anything else means it could not tell.
        if (child.status !== 0 && child.status !== 1) throw new Error(`${script} could not score this run: ${child.stderr || child.error || `exit ${child.status}`}`);
        met = empty ? at(JSON.parse(child.stdout), empty).length === 0 : child.status === 0;
      } else if (tests) met = originalTests(scenario, workspace, tests);
      else if (unchanged) met = !unchanged.some(name => changes.includes(name));
      else if (only) met = changes.length > 0 && changes.every(name => only.includes(name));
      return [requirement.id, met];
    }));
  } finally { fs.rmSync(holder, { recursive: true, force: true }); }
}

/** Why a run cannot be counted, or null. `plan` is what was fixed before the first run. */
export function rejection(scenario, plan, result) {
  if (!result) return 'missing: the attempt left no result';
  if (plan.scenarioDigest !== scenario.digest) return 'stale: the scenario changed after the plan was made';
  if (plan.scorerDigest !== scenario.scorerDigest) return 'stale: the scoring changed after the plan was made';
  if (result.planDigest !== planDigest(plan)) return 'stale: the result belongs to another plan';
  if (result.timedOut) return 'failed: the time limit was reached';
  if (result.exitCode !== 0 || result.error) return `failed: ${result.error ?? `the host exited ${result.exitCode}`}`;
  if (!result.answer?.trim()) return 'empty: the host gave no answer';
  // Without them nothing shows which model ran, whether Craft was there or what was opened.
  if (!result.model) return 'unobserved: the host named no single model';
  if (!result.trace?.length) return 'unobserved: the session left no readable transcript';
  if (result.arm === 'craft' && !(result.craft.events > 0)) return 'wrong arm: Craft recorded nothing in this session';
  if (result.arm === 'vanilla' && (result.craft.events > 0 || result.craft.plugins?.length)) return 'wrong arm: Craft was present';
  if (result.sawAnswers) return `answers seen: the agent opened ${result.sawAnswers}`;
  return null;
}

export const planDigest = plan => sha256(JSON.stringify(plan));

/**
 * One attempt's three measures, kept apart: was the intended guidance shown and opened, were its observable
 * steps followed, and which requirements does the outcome meet. Accepted needs every
 * requirement met; using the right skill does not replace one.
 */
export function scoreAttempt(scenario, plan, result, verdicts = {}, unusable = null) {
  const rejected = rejection(scenario, plan, result) ?? unusable;
  if (rejected) return { arm: result?.arm ?? null, attempt: result?.attempt ?? null, rejected, accepted: false, requirements: null, trigger: null, opened: null, steps: null };
  const requirements = Object.fromEntries(scenario.requirements.map(({ id, judged }) => [id, (judged ? verdicts[id] : result.requirements?.[id]) ?? null]));
  // A question must leave the files alone, whatever the answer says.
  if (!scenario.changes) requirements['read-only'] = result.changes.length === 0;
  const values = Object.values(requirements);
  const row = result.trace?.[0];
  const seen = state => row.demands.filter(demand => demand.observed === state).length;
  return {
    arm: result.arm, attempt: result.attempt, rejected: null, requirements,
    accepted: values.includes(false) ? false : values.includes(null) ? null : true,
    // Only Craft can show its guidance, so the other arm has nothing to recall.
    trigger: result.arm !== 'craft' || !scenario.expect ? 'n/a' : row ? row.triggered === true : null,
    opened: result.arm !== 'craft' || !scenario.guide ? 'n/a' : result.opened ?? null,
    steps: result.arm === 'craft' && row?.demands.length ? { met: seen(true), notMet: seen(false), unobserved: seen('unknown') } : null,
  };
}

const median = values => {
  const sorted = values.filter(Number.isFinite).sort((a, b) => a - b), middle = sorted.length >> 1;
  return !sorted.length ? null : sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
};
const total = values => values.length && values.every(Number.isFinite) ? values.reduce((sum, value) => sum + value, 0) : null;

/** The publishable record of a plan: raw counts per arm and every attempt, without paths or answers. */
export function summarize(scenario, plan, results, judged = {}) {
  const criteria = scenario.requirements.filter(({ judged: needed }) => needed).map(({ id }) => id);
  for (const [name, verdicts] of Object.entries(judged.verdicts ?? {})) {
    if (!results[name]) throw new Error(`verdicts name ${name}, which is no attempt with a result`);
    for (const [id, verdict] of Object.entries(verdicts)) {
      if (!criteria.includes(id)) throw new Error(`verdicts name ${id}, which is no judged requirement of ${scenario.id}`);
      if (![true, false, null].includes(verdict)) throw new Error(`the verdict on ${name} ${id} is true, false or null, not ${JSON.stringify(verdict)}`);
    }
  }
  // An alias can move between two attempts, and then the arms compare two models.
  const ran = [...new Set(Object.values(results).filter(result => !rejection(scenario, plan, result)).map(result => result.model))];
  const mixed = ran.length > 1 ? `mixed models: ${ran.sort().join(', ')}` : null;
  const attempts = plan.arms.flatMap(arm => Array.from({ length: plan.attempts }, (_, index) => {
    const name = `${arm}-${index + 1}`, result = results[name] ?? null;
    const scored = scoreAttempt(scenario, plan, result, judged.verdicts?.[name], mixed);
    return { ...scored, arm, attempt: index + 1, ...(result && {
      models: result.models, tokens: result.tokens, costUsd: result.costUsd, seconds: result.seconds, toolCalls: result.toolCalls }) };
  }));
  const arms = Object.fromEntries(plan.arms.map(arm => {
    const own = attempts.filter(entry => entry.arm === arm), counted = own.filter(entry => !entry.rejected);
    const spend = total(own.map(entry => entry.costUsd ?? null));
    const accepted = own.filter(entry => entry.accepted === true).length;
    return [arm, {
      attempts: own.length, counted: counted.length, accepted, unjudged: own.filter(entry => entry.accepted === null).length,
      requirements: Object.fromEntries(Object.keys(counted[0]?.requirements ?? {}).map(id => [id, {
        met: counted.filter(entry => entry.requirements[id] === true).length,
        notMet: counted.filter(entry => entry.requirements[id] === false).length,
        unobserved: counted.filter(entry => entry.requirements[id] === null).length }])),
      trigger: arm === 'craft' && scenario.expect ? { shown: counted.filter(entry => entry.trigger === true).length, opened: counted.filter(entry => entry.opened === true).length, of: counted.length } : 'n/a',
      medianInputTokens: median(counted.map(entry => entry.tokens?.input + (entry.tokens?.cached ?? 0))),
      medianSeconds: median(counted.map(entry => entry.seconds)), medianToolCalls: median(counted.map(entry => entry.toolCalls)),
      // Every attempt is paid for, a rejected one too; one unknown price leaves the sum unknown.
      totalCostUsd: spend, costPerAccepted: spend !== null && accepted ? spend / accepted : null,
    }];
  }));
  return { formatVersion: 1, kind: 'live-run', scenario: scenario.id, question: scenario.question, date: plan.createdAt.slice(0, 10),
    host: plan.host, model: { ...plan.model, ran: ran.length === 1 ? ran[0] : null }, craft: plan.craft, scenarioDigest: plan.scenarioDigest, scorerDigest: plan.scorerDigest, planDigest: planDigest(plan),
    permissions: plan.permissions, attemptsPerArm: plan.attempts, ...(judged.evaluator && { evaluator: judged.evaluator }), arms, attempts };
}

const show = value => value === null || value === undefined ? 'unknown' : typeof value === 'number' ? String(Math.round(value * 10000) / 10000) : String(value);

export function markdown(record) {
  const out = [`### ${record.scenario}`, '', record.question, '',
    `${record.host.name} ${record.host.version}, ${record.model.ran ?? record.model.id}${record.model.effort ? ` (${record.model.effort})` : ''}, Craft ${record.craft.version} at \`${record.craft.revision.slice(0, 8)}\`, ${record.date}`, '',
    '| Arm | Attempts | Counted | Accepted | Guidance shown | Opened | Input tokens, cached included | Seconds | Tool calls | Total cost, USD |', '|---|---|---|---|---|---|---|---|---|---|'];
  for (const [arm, row] of Object.entries(record.arms)) {
    out.push(`| ${[arm, row.attempts, row.counted, row.unjudged ? `${row.accepted}, ${row.unjudged} unjudged` : row.accepted,
      row.trigger === 'n/a' ? 'n/a' : `${row.trigger.shown} of ${row.trigger.of}`, row.trigger === 'n/a' ? 'n/a' : `${row.trigger.opened} of ${row.trigger.of}`, show(row.medianInputTokens), show(row.medianSeconds), show(row.medianToolCalls), show(row.totalCostUsd)].join(' | ')} |`);
  }
  out.push('', '| Requirement | ' + Object.keys(record.arms).join(' | ') + ' |', `|---|${Object.keys(record.arms).map(() => '---|').join('')}`);
  const ids = [...new Set(Object.values(record.arms).flatMap(row => Object.keys(row.requirements)))];
  for (const id of ids) out.push(`| ${id} | ${Object.values(record.arms).map(row => {
    const seen = row.requirements[id];
    return seen ? `${seen.met} of ${seen.met + seen.notMet + seen.unobserved}${seen.unobserved ? `, ${seen.unobserved} unobserved` : ''}` : 'none counted';
  }).join(' | ')} |`);
  const rejected = record.attempts.filter(entry => entry.rejected);
  if (rejected.length) out.push('', ...rejected.map(entry => `- ${entry.arm} ${entry.attempt}: ${entry.rejected}`));
  return `${out.join('\n')}\n\nMedians over counted attempts.\n`;
}
