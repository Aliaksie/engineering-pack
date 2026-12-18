import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';
import test from 'node:test';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { alone, classify, documentation, extract, literals, outside, searchesOf, shape, summarize } from '../tooling/search-misses.mjs';

const script = fileURLToPath(new URL('../tooling/search-misses.mjs', import.meta.url));
const binary = process.env.CRAFT_NATIVE_BINARY;

test('a pattern that names no single code name is told apart by what it looks for', () => {
  const cases = {
    '\\bcomputeTotal\\b': 'name',
    'pub fn read_state': 'name',
    'pub fn read_state|pub\\(crate\\) fn read_state': 'several-names',
    '^fn text\\|^pub(super) fn text': 'several-names',
    'computeTotal\\|reportTotal': 'several-names',
    'pub fn ': 'outline',
    'fn .*stop': 'outline',
    '^use \\|^mod ': 'cross-file',
    'import .* from': 'cross-file',
    'verified.json': 'text',
    '"callers"': 'text',
    '--sync': 'text',
    'timeout: [0-9]+': 'text',
    'how does the hook decide': 'meaning',
    'computeTotal\\|how totals are summed': 'meaning',
  };
  for (const [pattern, kind] of Object.entries(cases)) assert.equal(shape(pattern), kind, pattern);
  // A fixed string is one alternative, whatever its bars.
  assert.equal(shape('a|b c', true), 'text');
});

test('an outcome the hook recorded decides the kind before the pattern does', () => {
  const name = { search: 'name', name: 'computeTotal', pattern: 'computeTotal', literal: false, places: ['src'] };
  assert.equal(classify(name, { answered: true }).kind, 'answered');
  assert.deepEqual(classify(name, { skipped: 'withheld', withheld: 'too-many-rows' }), { kind: 'common-name', reason: 'withheld:too-many-rows' });
  assert.deepEqual(classify(name, { skipped: 'withheld', withheld: 'no-rows' }), { kind: 'name', reason: 'withheld:no-rows' });
  assert.deepEqual(classify(name, { skipped: 'withheld', withheld: 'no-rows', gone: true }), { kind: 'gone', reason: 'withheld:no-rows' });
  assert.equal(classify(name, { skipped: 'repeated' }).kind, 'replay-limit');
  assert.equal(classify(name, null).kind, 'unreplayed');
  assert.equal(classify(name, null, true).kind, 'other-checkout');
  assert.equal(classify({ ...name, places: ['docs/ROUTING.md'] }, { skipped: 'withheld', withheld: 'no-rows' }).kind, 'docs');
  assert.equal(classify({ search: 'skipped', reason: 'not-code' }, null).kind, 'output-filter');
  assert.equal(classify({ search: 'skipped', reason: 'unsupported-form' }, null).kind, 'form');
  assert.equal(classify({ search: 'none' }, null).kind, 'file-search');
  assert.equal(classify({ search: 'skipped', reason: 'not-identifier', pattern: 'pub fn ', places: ['.'] }, null).kind, 'outline');
});

test('places are documentation or outside the checkout by their path', () => {
  assert.ok(documentation('docs') && documentation('docs/adr/0001.md') && documentation('README.md') && documentation('CHANGELOG.md'));
  assert.ok(!documentation('engine/src') && !documentation('.'));
  assert.ok(outside('..', '', '/repo') && outside('../../x', 'engine', '/repo'));
  assert.ok(!outside('..', 'engine', '/repo') && !outside('../other', 'engine', '/repo'));
  assert.ok(outside('/elsewhere/x', '', '/repo') && !outside('/repo/src', '', '/repo'));
});

test('a line of several searches counts each, and each code name can be replayed alone', () => {
  const reading = { search: 'skipped', reason: 'unsupported-form', searches: [
    { search: 'name', name: 'computeTotal', pattern: "compute'Total", literal: true, places: ['src dir'] },
    { search: 'skipped', reason: 'not-code' },
  ] };
  const each = searchesOf(reading);
  assert.deepEqual(each.map(one => one.several), [true, true]);
  assert.equal(alone(each[0].reading), "rg -n -F -e 'compute'\\''Total' 'src dir'");
  assert.deepEqual(searchesOf({ search: 'name' }), [{ reading: { search: 'name' }, several: false }]);
  const summary = summarize([{ kind: 'name', reason: 'r', count: 3, several: true, folder: '', command: 'x' }, { kind: 'name', reason: 'r', count: 1, folder: '', command: 'y' }]);
  assert.deepEqual(summary.kinds.name, { searches: 2, runs: 4, several: 3 });
  assert.equal(summary.severalLines, 1);
});

test('searches are read from Claude transcripts, folded by folder and command', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-misses-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const call = (cwd, command) => JSON.stringify({ type: 'assistant', cwd, message: { content: [{ type: 'tool_use', name: 'Bash', input: { command } }] } });
  const file = path.join(root, 'session.jsonl');
  fs.writeFileSync(file, [call(root, 'rg -n computeTotal src'), call(root, 'rg -n computeTotal src'), call(path.join(root, 'src'), 'rg -n computeTotal .'),
    call('/elsewhere', 'rg x'), call(root, 'ls -la'), 'not json'].join('\n'));
  const found = extract([file], root);
  assert.deepEqual(found.map(({ folder, count, host }) => [folder, count, host]), [['', 2, 'claude'], ['src', 1, 'claude'], [null, 1, 'claude']]);
});

test('JavaScript string literals are read decoded, and none built at run time', () => {
  const code = "store('c',`async cmd=>text((await tools.exec_command({cmd})).output)`)\n"
    + "await eval(load('c'))(`rg -n 'computeTotal' src`); // `rg skipped`\n"
    + 'text(await tools.exec_command({cmd:"grep -rn \\"a b\\" docs",max_output_tokens:10}));\n'
    + 'await run(`rg ${name} src`); await run(\'it\\\'s\');';
  assert.deepEqual(literals(code), ['c', 'async cmd=>text((await tools.exec_command({cmd})).output)', 'c', "rg -n 'computeTotal' src", 'grep -rn "a b" docs', "it's"]);
});

test('Codex searches are read from exec calls of rollouts started in the checkout', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-misses-codex-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const rollout = (cwd, input) => [
    { type: 'session_meta', payload: { cwd } },
    { type: 'response_item', payload: { type: 'message', role: 'assistant', content: [{ type: 'output_text', text: 'Find where totals are computed.' }] } },
    { type: 'response_item', payload: { type: 'custom_tool_call', name: 'exec', input } },
  ].map(record => JSON.stringify(record)).join('\n');
  fs.writeFileSync(path.join(root, 'mine.jsonl'), rollout(path.join(root, 'src'), 'text(await tools.exec_command({cmd:"rg -n computeTotal ."}));'));
  fs.writeFileSync(path.join(root, 'other.jsonl'), rollout('/elsewhere/project', 'text(await tools.exec_command({cmd:"rg -n secretName ."}));'));
  const found = extract([path.join(root, 'mine.jsonl'), path.join(root, 'other.jsonl')], root);
  assert.deepEqual(found, [{ folder: 'src', command: 'rg -n computeTotal .', count: 1, host: 'codex', context: 'Find where totals are computed.' }]);
});

test('a replay answers a code name from the index and names why the others get none', { skip: !binary && 'needs CRAFT_NATIVE_BINARY' }, t => {
  const root = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-misses-repo-')));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const git = (...args) => assert.equal(spawnSync('git', ['-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.test', '-c', 'commit.gpgsign=false', ...args], { cwd: root }).status, 0);
  fs.mkdirSync(path.join(root, 'src'));
  fs.writeFileSync(path.join(root, 'src/total.mjs'), 'export function computeTotal(items) {\n  return items.length;\n}\n');
  fs.writeFileSync(path.join(root, 'src/report.mjs'), "import { computeTotal } from './total.mjs';\nexport const report = items => computeTotal(items);\n");
  git('init', '-q'); git('add', '.'); git('commit', '-qm', 'fixture');
  const call = command => JSON.stringify({ type: 'assistant', cwd: root, message: { content: [{ type: 'tool_use', name: 'Bash', input: { command } }] } });
  const transcript = path.join(root, '.transcript.jsonl');
  fs.writeFileSync(transcript, ['rg -n computeTotal src', 'grep -rn "how totals add up" src', 'git log | grep total', 'rg -n computeTotal src; rg -n missingName src',
    'rg -n "unknownTotal" src'].map(call).join('\n'));
  fs.writeFileSync(path.join(root, 'src/notes.mjs'), '// unknownTotal is only named here\n');
  git('add', 'src'); git('commit', '-qm', 'notes');
  const out = path.join(root, '.misses.json');
  const child = spawnSync(process.execPath, [script, transcript, '--root', root, '--replay', '--binary', binary, '--out', out, '--json'], { encoding: 'utf8' });
  assert.equal(child.status, 0, child.stderr);
  const { searches } = JSON.parse(fs.readFileSync(out, 'utf8'));
  const kinds = Object.fromEntries(searches.map(s => [`${s.command}${s.several ? ` #${s.reading.name ?? s.reading.reason}` : ''}`, s.kind]));
  assert.deepEqual(kinds, {
    'rg -n computeTotal src': 'answered',
    'grep -rn "how totals add up" src': 'meaning',
    'git log | grep total': 'output-filter',
    'rg -n computeTotal src; rg -n missingName src #computeTotal': 'answered',
    'rg -n computeTotal src; rg -n missingName src #missingName': 'gone',
    'rg -n "unknownTotal" src': 'name',
  });
  // The replay leaves the project's own Craft state alone.
  assert.ok(!fs.existsSync(path.join(root, '.craft')));
});
