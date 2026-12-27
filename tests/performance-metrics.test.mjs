import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { ALERTED, bencherMetrics, testbed } from '../.github/benchmarks/bencher-metrics.mjs';
import { largeIndex } from '../.github/benchmarks/large-index.mjs';
import { ARTIFACTS_BUDGET, BUDGET, sizeFailure } from '../.github/benchmarks/size-budget.mjs';

const run = (seconds, extra = {}) => ({ time_wall_clock: { value: seconds, unit: 'second' }, time_user: { value: seconds / 2, unit: 'second' }, ...extra });
const results = {
  cells: [{ name: 'hook/stop/native', file: 'native.json' }, { name: 'hook/stop/launcher', file: 'launcher.json' }, { name: 'startup/native', file: 'windows.json' }],
  runtime: { nativeBytes: 1000, pluginBytes: 2000 }
};
const exports = {
  'native.json': { results: [{ measurements: [run(0.003, { instructions: { value: 30, unit: 'count' } }), run(0.001, { memory_peak_resident: { value: 4194304, unit: 'byte' } }), run(0.002)] }] },
  'launcher.json': { results: [{ measurements: [run(0.004, { instructions: { value: 9, unit: 'count' } })] }] },
  'windows.json': { results: [{ measurements: [run(0.005), run(0.007)] }] }
};

test('maps every recorded Hyperfine metric to a Bencher measure with median and range', () => {
  const metrics = bencherMetrics(results, file => exports[file]);
  assert.deepEqual(metrics['hook/stop/native'].latency, { value: 2e6, lower_value: 1e6, upper_value: 3e6 });
  assert.deepEqual(metrics['hook/stop/native']['cpu-user-time'], { value: 1e6, lower_value: 5e5, upper_value: 1.5e6 });
  assert.equal(metrics['hook/stop/native']['peak-memory'].value, 4194304);
  assert.equal(metrics['hook/stop/native'].instructions.value, 30);
  assert.equal(metrics['startup/native'].latency.value, 6e6, 'even run counts use the middle pair');
  assert.deepEqual(metrics['hook/stop/native']['latency-p95'], { value: 3e6 });
  assert.deepEqual(metrics['startup/native']['latency-p95'], { value: 7e6 });
  assert.deepEqual(metrics['install/native-binary'], { 'file-size': { value: 1000 } });
  assert.deepEqual(metrics['install/plugin'], { 'file-size': { value: 2000 } });
});

test('only the cells that alert report their fastest run, the measure the workflow sets its threshold on', () => {
  const cells = [{ name: 'hook/tool-edit/native', file: 'native.json' }, { name: 'hook/stop/native', file: 'native.json' }];
  const metrics = bencherMetrics({ ...results, cells }, file => exports[file]);
  assert.deepEqual(metrics['hook/tool-edit/native']['latency-min'], { value: 1e6 });
  assert.equal(metrics['hook/stop/native']['latency-min'], undefined);
  const workflow = fs.readFileSync(new URL('../.github/workflows/performance.yml', import.meta.url), 'utf8');
  assert.deepEqual([...workflow.matchAll(/--threshold-measure (\S+)/g)].map(match => match[1]), ['latency-min']);
  assert.equal(ALERTED.size, 10);
});

test('omits metrics a platform did not record and counters that measure a launcher shell', () => {
  const metrics = bencherMetrics(results, file => exports[file]);
  assert.equal(metrics['startup/native']['peak-memory'], undefined);
  assert.equal(metrics['hook/stop/launcher'].instructions, undefined);
  assert.equal(metrics['hook/stop/launcher'].latency.value, 4e6);
});

test('reports the mean CPU time on Windows, where it is charged in whole scheduler ticks', () => {
  const tick = 0.015625, ticked = (user) => ({ time_wall_clock: { value: 0.01, unit: 'second' }, time_user: { value: user, unit: 'second' } });
  const windows = { ...results, platform: { os: 'win32' }, cells: [{ name: 'hook/stop/native', file: 'ticks.json' }] };
  const read = () => ({ results: [{ measurements: [ticked(0), ticked(0), ticked(tick), ticked(0)] }] });
  assert.equal(bencherMetrics(windows, read)['hook/stop/native']['cpu-user-time'].value, tick / 4 * 1e9);
  assert.equal(bencherMetrics({ ...windows, platform: { os: 'linux' } }, read)['hook/stop/native']['cpu-user-time'].value, 0, 'elsewhere the median');
});

test('takes peak memory measured outside Hyperfine only where Hyperfine recorded none', () => {
  const memory = { 'startup/native': [5e6, 7e6, 6e6], 'hook/stop/native': [9e9] };
  const metrics = bencherMetrics({ ...results, memory }, file => exports[file]);
  assert.deepEqual(metrics['startup/native']['peak-memory'], { value: 6e6, lower_value: 5e6, upper_value: 7e6 });
  assert.equal(metrics['hook/stop/native']['peak-memory'].value, 4194304);
});

test('reports the indexing of each large checkout by phase with its bytes', () => {
  const index = { bytes: 5000, phasesMs: { extract: 30, store: 90 }, unchanged: { phasesMs: { store: 2 } }, edited: { phasesMs: { store: 7 } }, warmUp: { wallTimeMs: 400 } };
  const metrics = bencherMetrics({ ...results, afterSearch: { datasets: [{ name: 'big', index }, { name: 'unmeasured' }] } }, file => exports[file]);
  assert.deepEqual(metrics['after-search/big/index/store'], { 'file-size': { value: 5000 }, latency: { value: 90e6 } });
  assert.deepEqual(metrics['after-search/big/index/extract'], { latency: { value: 30e6 } });
  assert.deepEqual(metrics['after-search/big/index/unchanged-store'], { latency: { value: 2e6 } });
  assert.deepEqual(metrics['after-search/big/index/warm-up'], { latency: { value: 400e6 } });
  assert.deepEqual(metrics['after-search/big/index/edited-store'], { latency: { value: 7e6 } });
  assert.equal(Object.keys(metrics).some(name => name.includes('unmeasured')), false);
});

test('times a refresh after one edit as the median of several and puts the file back', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-large-index-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  fs.writeFileSync(path.join(root, 'source.go'), 'package source\n');
  // Stands in for Craft, run by Node: it logs what each operation saw and reports the store
  // times of the edited refreshes out of order.
  fs.writeFileSync(path.join(root, 'project-evidence'), `const fs = require('node:fs');
    const content = fs.readFileSync('source.go', 'utf8'), edited = content.includes('// edit');
    fs.appendFileSync('seen.log', JSON.stringify([process.argv[2], content]) + '\\n');
    const store = edited ? [9, 3, 7, 1, 5][Number(content.trim().split(' ').at(-1))] : 2;
    fs.mkdirSync('.craft/state/intelligence', { recursive: true });
    console.log(JSON.stringify({ changed: edited ? 1 : 0, wallTimeMs: store * 10, phasesMs: { store } }));`);
  const report = largeIndex(process.execPath, root, 'source.go');
  assert.deepEqual(report.edited, { changed: [1, 1, 1, 1, 1], wallTimeMs: 50, phasesMs: { store: 5 }, storeMs: [9, 3, 7, 1, 5] });
  assert.equal(fs.readFileSync(path.join(root, 'source.go'), 'utf8'), 'package source\n');
  const seen = fs.readFileSync(path.join(root, 'seen.log'), 'utf8').trim().split('\n').map(line => JSON.parse(line));
  assert.equal(new Set(seen.map(([, content]) => content)).size, 6, 'every edit differs from the last and from the original');
  assert.deepEqual(seen.at(-1), ['refresh', 'package source\n'], 'the index ends as it began');
});

test('names the testbed by runner label and CPU model', () => {
  assert.equal(testbed('windows-latest', 'AMD EPYC 7763 64-Core Processor                '), 'windows-latest-amd-epyc-7763');
  assert.equal(testbed('windows-latest', 'INTEL(R) XEON(R) PLATINUM 8573C'), 'windows-latest-intel-xeon-platinum-8573c');
  assert.equal(testbed('macos-latest', 'Apple M1 (Virtual)'), 'macos-latest-apple-m1-virtual');
  assert.equal(testbed('ubuntu-latest', 'Intel(R) Xeon(R) CPU E5-2673 v4 @ 2.30GHz'), 'ubuntu-latest-intel-xeon-e5-2673-v4');
  assert.equal(testbed('ubuntu-latest', null), 'ubuntu-latest');
});

test('the size budget passes growth within its tolerance and names the line to raise beyond it', () => {
  const budget = { 'x86_64-unknown-linux-gnu': 1000 };
  assert.equal(sizeFailure('x86_64-unknown-linux-gnu', 1020, budget, 0.02), null);
  assert.equal(sizeFailure('x86_64-unknown-linux-gnu', 500, budget, 0.02), null);
  assert.match(sizeFailure('x86_64-unknown-linux-gnu', 1021, budget, 0.02), /exceed .* budget of 1000 bytes .*size-budget\.mjs/);
  assert.match(sizeFailure('riscv64gc-unknown-linux-gnu', 1, budget, 0.02), /no size budget for riscv64gc/);
  assert.match(sizeFailure('x86_64-unknown-linux-gnu', undefined, budget, 0.02), /exceed/);
  assert.match(sizeFailure('x86_64-unknown-linux-gnu', 2000, budget, 0.02, 'install/artifacts-binary'), /^install\/artifacts-binary: 2000 bytes/);
});

test('every release target has a size budget', () => {
  const declared = JSON.parse(fs.readFileSync(new URL('../tooling/native/targets.json', import.meta.url), 'utf8'));
  const targets = declared.map(entry => entry.target);
  assert.ok(targets.length > 0);
  assert.deepEqual(Object.keys(BUDGET).toSorted(), targets.toSorted());
  assert.deepEqual(Object.keys(ARTIFACTS_BUDGET).toSorted(), targets.toSorted());
});

test('the after-search deadline is Craft\'s own unless a host stops its hooks sooner', async () => {
  const { AFTER_SEARCH_DEADLINE_MS, deadlineFor, deadlines } = await import('../.github/benchmarks/deadline.mjs');
  const hosts = { quick: { hookTimeout: { seconds: 0.5, setBy: 'export' } }, slow: { hookTimeout: { seconds: 10, setBy: 'export' } },
    open: { hookTimeout: { seconds: null, setBy: 'host' } }, none: {} };
  assert.equal(deadlineFor('quick', hosts), 500);
  assert.equal(deadlineFor('slow', hosts), AFTER_SEARCH_DEADLINE_MS);
  assert.equal(deadlineFor('open', hosts), AFTER_SEARCH_DEADLINE_MS);
  assert.deepEqual(Object.keys(deadlines(hosts)), ['quick', 'slow', 'open'], 'only hosts that run hooks');
  // Every host that runs hooks says how long it lets one run, and who set it.
  const declared = deadlines();
  assert.ok(['claude', 'codex', 'cursor', 'copilot', 'gemini', 'antigravity', 'opencode'].every(host => declared[host]?.setBy));
});

test('each run past the deadline fails on its own; the no-index cases are held to the matched no-op', async () => {
  const { overDeadline, overNoop } = await import('../.github/benchmarks/deadline.mjs');
  assert.deepEqual(overDeadline('cell', [0.2, 1.2, 0.9, 1.0], 1000), ['cell: run 2 took 1200 ms, over the 1000 ms deadline']);
  assert.equal(overNoop('cell', [0.03, 0.04, 0.05], [0.02, 0.02, 0.03], 25), null);
  assert.match(overNoop('cell', [0.06, 0.07, 0.08], [0.02, 0.02, 0.03], 25), /^cell: median 50 ms above the matched no-op/);
});
