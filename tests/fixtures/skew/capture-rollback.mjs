// Record a rollback: a session on a release that keeps the value ledger, then the same session
// resumed and a second one run on an earlier release, for the version skew replay:
// `node tests/fixtures/skew/capture-rollback.mjs <0.0.12-binary> <0.0.11-binary> <new-directory>`.
// Isolated HOME and Git configuration; a fixed author and date make the commit identical.
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const [newer, older, target] = process.argv.slice(2);
if (!newer || !older || !target) throw new Error('usage: capture-rollback.mjs <newer-craft> <older-craft> <new-directory>');
if (fs.existsSync(target)) throw new Error(`${target} exists`);
fs.mkdirSync(target, { recursive: true });
const out = fs.realpathSync(target);
const project = path.join(out, 'project');
const home = path.join(out, 'home');
fs.mkdirSync(home);
fs.mkdirSync(path.join(project, '.craft'), { recursive: true });
fs.mkdirSync(path.join(project, 'tests'));

const { CRAFT_ORGANIZATION_CONFIG, CRAFT_PACKAGE_ROOT, ...inherited } = process.env;
const env = { ...inherited, HOME: home, USERPROFILE: home, GIT_CONFIG_NOSYSTEM: '1', CRAFT_EVIDENCE_WARM: '0',
  GIT_AUTHOR_DATE: '2026-11-01T00:00:00Z', GIT_COMMITTER_DATE: '2026-11-01T00:00:00Z' };
const run = (command, args, input) => {
  const result = spawnSync(command, args, { cwd: project, env, input, encoding: 'utf8' });
  if (result.status !== 0) throw new Error(`${command} ${args.join(' ')}: ${result.stderr || result.stdout}`);
  return result;
};
const git = (...args) => run('git', ['-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false',
  '-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.test', ...args]);
const suite = path.join(project, 'tests/a.test.js');
const write = (a, b) => fs.writeFileSync(suite, "import test from 'node:test';\n"
  + `${a}('a', () => { assert.equal(1, 1); });\n${b}('b', () => { assert.equal(2, 2); });\n`);
const hook = (binary, session, lifecycle, extra) => run(binary,
  ['hook', 'claude', lifecycle, '--package', 'craft-delivery', '--handler', 'deliver', '--scope', 'any'],
  JSON.stringify({ session_id: session, cwd: project, ...extra }));
const edited = { tool_name: 'Edit', tool_input: { file_path: suite }, tool_response: {} };
const ends = (binary, session) => {
  hook(binary, session, 'turn-end', { stop_hook_active: false });
  hook(binary, session, 'turn-end', { stop_hook_active: true });
};

fs.writeFileSync(path.join(project, '.craft/project.json'),
  JSON.stringify({ formatVersion: 1, routing: { sessionSummary: true } }));
write('test', 'test');
git('init', '-q', '-b', 'main');
git('add', '-A');
git('commit', '-qm', 'chore: start');

hook(newer, 'skew-session-1', 'session-start', { source: 'startup' });
write('test.skip', 'test');
hook(newer, 'skew-session-1', 'after-tool', edited);
ends(newer, 'skew-session-1');
// The ledger as the newer release left it: the rollback must not change it.
fs.copyFileSync(path.join(project, '.craft/state/ledger.json'), path.join(out, 'ledger-before.json'));
hook(older, 'skew-session-1', 'session-start', { source: 'resume' });
ends(older, 'skew-session-1');
hook(older, 'skew-session-2', 'session-start', { source: 'startup' });
write('test.skip', 'test.skip');
hook(older, 'skew-session-2', 'after-tool', edited);
ends(older, 'skew-session-2');
console.log(`captured into ${out}: copy ledger-before.json, project/.craft/project.json and project/.craft/state (without *.lock)`);
