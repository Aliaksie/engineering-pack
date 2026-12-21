#!/usr/bin/env node
// Scores Java call resolution against frozen compiler labels: grep, `craft locate --callers`
// (by name) and `craft locate --implementations` (by declared types) on the same revision.
// Labels come from javac's attribution at the pinned commit (evals/resolution/*.json); this
// tool only reads them, runs the lookups on a clone at that commit and counts.
import { execFile, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

/// The labels with places spelled out: each method's `at` as `path:line`, each call's target
/// as a method index or `external`.
export function expand(labels) {
  const at = ([file, line]) => `${labels.paths[file]}:${line}`;
  const methods = labels.methods.map((method, index) => ({
    ...method, index, at: at(method.at), direct: method.direct.map(at), indirect: (method.indirect ?? []).map(at),
    name: method.signature.slice(0, method.signature.indexOf('(')),
    entry: `${method.type}.${method.signature}`,
  }));
  const calls = labels.calls.map(([file, line, column, name, target]) => ({
    path: labels.paths[file], line, column, name, site: `${labels.paths[file]}:${line}:${column}`,
    target: typeof target === 'number' ? target : null, external: typeof target === 'string' ? target : null,
  }));
  return { methods, calls, scope: labels.scope };
}

const inScope = (scope, file) => scope.some(prefix => file.startsWith(prefix));

/// Counts of a predicted set against a labeled one.
export function compare(labeled, predicted) {
  const truth = new Set(labeled), found = new Set(predicted);
  const tp = [...found].filter(item => truth.has(item)).length;
  return { tp, fp: found.size - tp, fn: truth.size - tp };
}

function add(total, part) {
  for (const key of ['tp', 'fp', 'fn']) total[key] += part[key];
  return total;
}

function rates(total) {
  const ratio = (a, b) => (b ? Number((a / b).toFixed(3)) : null);
  return { ...total, precision: ratio(total.tp, total.tp + total.fp), recall: ratio(total.tp, total.tp + total.fn) };
}

/// The outcome of one call-site lookup against its label: `correct` (resolved to the labeled
/// declaration), `wrong` (resolved to another), `ambiguous` (with `listed` when the labeled
/// method is among the alternatives), `unresolved` or `other` (no source method named).
/// A call to a method outside the sources is right unless it resolves to a source method.
export function siteOutcome(call, method, result) {
  const entry = result.entry ?? {};
  const status = entry.status ?? result.status;
  const declared = entry.method?.declaration;
  const place = declared ? `${declared.path}:${declared.line}` : null;
  if (status === 'resolved') return method && place === method.at ? 'correct' : 'wrong';
  if (status === 'ambiguous') {
    const listed = method && (entry.alternatives ?? []).some(one => `${one.declaration?.path}:${one.declaration?.line}` === method.at);
    return listed ? 'ambiguous-listed' : 'ambiguous';
  }
  return status === 'unresolved' ? 'unresolved' : 'other';
}

/// The reason a site lookup gave, without the names it quotes, so reasons group.
export function reasonClass(result) {
  const reason = result.entry?.reason ?? result.reason ?? '';
  return reason.replace(/`[^`]*`/g, '_').replace(/\b[A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$]*)+\b/g, '_')
    .replace(/^[A-Za-z_$][\w$]* is not declared/, '_ is not declared').slice(0, 120);
}

/// Every score from the labels and what each tool answered:
/// `sites` (call-site JSON by site), `methods` (qualified-lookup JSON by method index),
/// `callers` (--callers JSON by name), `grep` (hit lines `path:line:text` by name).
export function score(labels, answers) {
  const { methods, calls, scope } = labels;
  // Call sites: does a lookup from the site name the method the compiler binds?
  const sites = { source: {}, external: {}, byReceiver: {}, byReason: {} };
  for (const call of calls) {
    const result = answers.sites[call.site];
    if (!result) continue;
    const method = call.target === null ? null : methods[call.target];
    const outcome = siteOutcome(call, method, result);
    const group = method ? sites.source : sites.external;
    group[outcome] = (group[outcome] ?? 0) + 1;
    if (method) {
      const via = result.entry?.receiver?.via ?? (result.entry?.shape?.includes('.') ? 'expression' : 'none');
      sites.byReceiver[via] ??= {};
      sites.byReceiver[via][outcome] = (sites.byReceiver[via][outcome] ?? 0) + 1;
      if (outcome !== 'correct') {
        const reason = outcome === 'wrong' ? 'resolved to another method' : reasonClass(result);
        sites.byReason[reason] = (sites.byReason[reason] ?? 0) + 1;
      }
    }
  }
  // Callers: the lines that call each method, by every tool.
  const lines = { grep: { tp: 0, fp: 0, fn: 0 }, callers: { tp: 0, fp: 0, fn: 0 }, implementations: { tp: 0, fp: 0, fn: 0 } };
  const abstained = { ambiguous: 0, unresolved: 0 };
  let scored = 0;
  const line = (file, at) => `${file}:${at}`;
  for (const method of methods) {
    const labeled = calls.filter(call => call.target === method.index).map(call => line(call.path, call.line));
    const result = answers.methods[method.index];
    if (!labeled.length || !result) continue;
    scored += 1;
    const calling = new RegExp(`(?:^|[^\\w$])${method.name.replace(/[\\^$.*+?()[\]{}|]/g, '\\$&')}\\s*\\(`);
    const grep = (answers.grep[method.name] ?? []).filter(hit => calling.test(hit.text)).map(hit => line(hit.path, hit.line));
    add(lines.grep, compare(labeled, grep));
    const named = (answers.callers[method.name]?.results ?? []).filter(row => inScope(scope, row.path)).map(row => line(row.path, row.line));
    add(lines.callers, compare(labeled, named));
    const rows = (result.callers ?? []).filter(row => inScope(scope, row.call.path));
    add(lines.implementations, compare(labeled, rows.filter(row => row.status === 'resolved').map(row => line(row.call.path, row.call.line))));
    const truth = new Set(labeled);
    for (const row of rows) if (row.status !== 'resolved' && truth.has(line(row.call.path, row.call.line))) abstained[row.status] = (abstained[row.status] ?? 0) + 1;
  }
  // Implementations: direct overriders the compiler finds against those reported.
  const candidates = { direct: { tp: 0, fp: 0, fn: 0 }, indirectReported: 0, indirectLabeled: 0, methods: 0, exact: 0 };
  for (const method of methods) {
    const result = answers.methods[method.index];
    const overridable = !method.static && !method.final && (method.abstract || method.owner === 'interface' || method.direct.length);
    if (!overridable || !result || result.status !== 'resolved') continue;
    candidates.methods += 1;
    const reported = (result.implementations ?? []).map(one => one.method && line(one.method.path, one.method.line)).filter(at => at && inScope(scope, at));
    const part = compare(method.direct, reported);
    add(candidates.direct, part);
    if (!part.fp && !part.fn) candidates.exact += 1;
    candidates.indirectLabeled += method.indirect.length;
    candidates.indirectReported += reported.filter(at => method.indirect.includes(at)).length;
  }
  // Entries: is each method found from its qualified name?
  const entries = {};
  for (const method of methods) {
    const status = answers.methods[method.index]?.status;
    if (status) entries[status] = (entries[status] ?? 0) + 1;
  }
  return {
    sites,
    callers: { methods: scored, grep: rates(lines.grep), callers: rates(lines.callers), implementations: { ...rates(lines.implementations), abstained } },
    implementations: { ...candidates, direct: rates(candidates.direct) },
    entries,
  };
}

/// Runs `jobs` (functions returning promises) at most `limit` at a time.
async function pool(jobs, limit) {
  const results = new Array(jobs.length);
  let next = 0;
  const worker = async () => { while (next < jobs.length) { const at = next++; results[at] = await jobs[at](); } };
  await Promise.all(Array.from({ length: Math.min(limit, jobs.length) }, worker));
  return results;
}

function run(binary, args, env) {
  return new Promise(resolve => execFile(binary, args, { env, maxBuffer: 1 << 28 }, (error, stdout, stderr) => {
    try { resolve(JSON.parse(stdout)); } catch { resolve({ status: 'failed', reason: `exit ${error?.code ?? 0}: ${String(stderr || stdout).slice(0, 300)}` }); }
  }));
}

/// A clone of the labeled repository at its pinned commit, with its index built.
function checkout(binary, repository, env) {
  const work = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-resolution-')));
  const clone = path.join(work, 'checkout');
  const git = (...args) => {
    const done = spawnSync('git', args, { encoding: 'utf8' });
    if (done.status !== 0) throw new Error(`git ${args[0]}: ${done.stderr}`);
  };
  git('clone', '-q', '--filter=blob:none', '--no-checkout', repository.url, clone);
  git('-C', clone, 'checkout', '-q', repository.commit);
  for (let round = 0; round < 200; round += 1) {
    const refresh = spawnSync(binary, ['project-evidence', 'refresh', '--enable', '--root', clone, '--max-duration-ms', '60000', '--json'], { encoding: 'utf8', env });
    if (refresh.status !== 0) throw new Error(`refresh: ${refresh.stderr}`);
    if (!JSON.parse(refresh.stdout).deferred) break;
  }
  return { work, clone };
}

function table(report) {
  const pct = value => (value === null ? '-' : `${(value * 100).toFixed(1)}%`);
  const row = (name, r) => `  ${name.padEnd(16)} tp ${String(r.tp).padStart(5)}  fp ${String(r.fp).padStart(5)}  fn ${String(r.fn).padStart(5)}  precision ${pct(r.precision).padStart(6)}  recall ${pct(r.recall).padStart(6)}`;
  const counts = object => Object.entries(object).sort((a, b) => b[1] - a[1]).map(([key, n]) => `${key} ${n}`).join(', ');
  const { sites, callers, implementations, entries } = report.score;
  return [
    `${report.repository} ${report.commit.slice(0, 12)}: ${report.calls} labeled calls, ${report.methods} methods`,
    `call sites, to source methods: ${counts(sites.source)}`,
    `call sites, to methods outside the sources: ${counts(sites.external)}`,
    ...Object.entries(sites.byReceiver).map(([via, outcomes]) => `  receiver ${via}: ${counts(outcomes)}`),
    'not correct, by reason:', ...Object.entries(sites.byReason).sort((a, b) => b[1] - a[1]).map(([reason, n]) => `  ${String(n).padStart(5)} ${reason}`),
    `callers of ${callers.methods} methods, by line:`,
    row('grep name(', callers.grep), row('--callers', callers.callers), row('--implementations', callers.implementations),
    `  --implementations left as ambiguous ${callers.implementations.abstained.ambiguous ?? 0}, unresolved ${callers.implementations.abstained.unresolved ?? 0}`,
    `direct implementations of ${implementations.methods} overridable methods (${implementations.exact} exact):`,
    row('--implementations', implementations.direct),
    `  indirect overriders labeled ${implementations.indirectLabeled}, reported ${implementations.indirectReported}`,
    `qualified entries: ${counts(entries)}`,
  ].join('\n') + '\n';
}

async function main(args) {
  const value = name => { const at = args.indexOf(name); return at >= 0 ? args[at + 1] : undefined; };
  const labelsFile = value('--labels') ?? path.join(ROOT, 'evals/resolution/gson-java.json');
  const binary = value('--binary') ?? path.join(ROOT, 'target/debug/craft');
  if (args.includes('--help')) {
    process.stderr.write('usage: resolution-score [--labels file.json] [--binary craft] [--jobs n] [--out report.json] [--json]\n');
    return 2;
  }
  const raw = JSON.parse(fs.readFileSync(labelsFile, 'utf8'));
  const probes = JSON.parse(fs.readFileSync(path.join(ROOT, 'evals/probes/unfamiliar-repos.json'), 'utf8'));
  const repository = probes.repositories[raw.repository];
  const labels = expand(raw);
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-resolution-home-'));
  const env = { ...process.env, HOME: home, USERPROFILE: home, CRAFT_EVIDENCE_WARM: '0' };
  const { work, clone } = checkout(binary, repository, env);
  try {
    // One lookup at a time by default: each holds the index while it runs.
    const jobs = Number(value('--jobs') ?? 1);
    const scope = labels.scope.flatMap(prefix => ['--path', prefix.replace(/\/$/, '')]);
    const sample = Number(value('--sample') ?? 0);
    if (sample) labels.calls = labels.calls.filter((_, at) => at % sample === 0);
    const sites = Object.fromEntries((await pool(labels.calls.map(call => async () =>
      [call.site, await run(binary, ['locate', '--root', clone, '--implementations', call.site, '--json'], env)]), jobs)));
    // A method of an anonymous class has no qualified name to look up.
    const wanted = labels.methods.filter(method => method.type).filter(method => labels.calls.some(call => call.target === method.index)
      || (!method.static && !method.final && (method.abstract || method.owner === 'interface' || method.direct.length)));
    const methods = Object.fromEntries(await pool(wanted.map(method => async () =>
      [method.index, await run(binary, ['locate', '--root', clone, '--implementations', method.entry, '--json'], env)]), jobs));
    const names = [...new Set(wanted.map(method => method.name))];
    // Every page of each name's rows.
    const callers = Object.fromEntries(await pool(names.map(name => async () => {
      const results = [];
      let after = null;
      for (let page = 0; page < 100; page += 1) {
        const result = await run(binary, ['locate', '--root', clone, '--callers', name, '--max-matches', '200', ...scope,
          ...(after ? ['--after', after] : []), '--json'], env);
        results.push(...(result.results ?? []));
        after = result.continuation;
        if (!after) return [name, { results, complete: result.route?.complete }];
      }
      return [name, { results, complete: false }];
    }), jobs));
    const grep = Object.fromEntries(names.map(name => {
      const found = spawnSync('git', ['grep', '-n', '-w', '-F', '-I', '-e', name, '--', ...labels.scope], { cwd: clone, encoding: 'utf8', maxBuffer: 1 << 28 }).stdout ?? '';
      return [name, found.split('\n').filter(Boolean).map(hit => {
        const [, file, at, text] = hit.match(/^(.*?):(\d+):(.*)$/) ?? [];
        return { path: file, line: Number(at), text };
      })];
    }));
    const report = { repository: raw.repository, commit: repository.commit, calls: labels.calls.length, methods: labels.methods.length,
      score: score(labels, { sites, methods, callers, grep }) };
    if (value('--out')) fs.writeFileSync(value('--out'), JSON.stringify({ ...report, answers: { sites, methods } }) + '\n');
    process.stdout.write(args.includes('--json') ? JSON.stringify(report) + '\n' : table(report));
    return 0;
  } finally {
    fs.rmSync(work, { recursive: true, force: true });
    fs.rmSync(home, { recursive: true, force: true });
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2)).then(code => { process.exitCode = code; }, error => { process.stderr.write(`${error.stack}\n`); process.exitCode = 1; });
}
