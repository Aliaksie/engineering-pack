import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { BEGIN, CAPABILITIES, DOC, END, HOOKS, RECORDS, missingAnchors, render as renderWith, splice, supportLevel, update, validate as validateWith } from '../tooling/host-verification.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const read = file => fs.readFileSync(new URL(file, `file://${root}`), 'utf8');
const data = () => JSON.parse(read(RECORDS));
const adapters = Object.keys(JSON.parse(read(CAPABILITIES)));
const hooks = JSON.parse(read(HOOKS));
const render = (records, release) => renderWith(records, release, hooks);
const validate = (records, exports) => validateWith(records, exports, hooks);
const { version } = JSON.parse(read('package.json'));

test('the verified-hosts records are valid and cover every shipped export', () => {
  assert.deepEqual(validate(data(), adapters), []);
});

test('the installation guide shows the current verified-hosts records', () => {
  const doc = read(DOC).replace(/\r\n/g, '\n');
  assert.equal(splice(doc, render(data(), version)), doc, 'run npm run docs:hosts');
});

test('an export no host claims is reported, including instruction-only ones', () => {
  const records = data();
  records.hosts.agents.exports = [];
  assert.ok(validate(records, adapters).includes('export agents belongs to no host'));
});

test('a record is rejected for private evidence, unknown results, a missing bound reason or a missing release', () => {
  const records = data();
  records.hosts.claude.bound = { minimum: null };
  records.records[0].evidence = 'http://github.com/x';
  records.records[1].evidence = 'https://github.com/Aliaksie/engineering-pack/blob/main/.internal/notes.md';
  records.records[2].features = { routing: 'passed', telepathy: 'worked' };
  delete records.records[3].craft.release;
  const problems = validate(records, adapters).join('\n');
  assert.match(problems, /hosts\.claude: bound needs a reason/);
  assert.match(problems, /records\[0\]: evidence must be a public https link/);
  assert.match(problems, /records\[1\]: evidence must be a public https link/);
  assert.match(problems, /records\[2\]: routing result must be one of/);
  assert.match(problems, /records\[2\]: unknown feature telepathy/);
  assert.match(problems, /records\[3\]: craft\.release/);
});

test('a release-notes review records no feature result', () => {
  const records = data();
  const review = records.records.find(record => record.check === 'release-notes');
  review.features = { skills: 'worked' };
  assert.match(validate(records, adapters).join('\n'), /release-notes review observes no feature/);
});

test('hosts without a host session read as having no recorded run; reviews do not count as runs', () => {
  const section = render(data(), version);
  assert.match(section, /\| \[Gemini CLI\][^\n]*\| Built, not run \|[^\n]*\| No recorded host run \|/);
  assert.match(section, /\| \[JetBrains AI Assistant\][^\n]*\| Built, not run \|[^\n]*\| No recorded host run \|/);
  assert.match(section, /Release notes reviewed/);
});

test('checks for a release after the pack version are marked as not yet released', () => {
  const records = data();
  records.records[0].craft.release = '99.0.0';
  assert.match(render(records, version), /#### Craft 99\.0\.0 \(not yet released\)/);
  assert.doesNotMatch(render(data(), '99.0.0'), /not yet released/);
});

test('a guide without markers is refused rather than rewritten', () => {
  assert.throws(() => splice('# Installation\n', render(data(), version)), /no verified-hosts markers/);
  assert.equal(splice(`a\n${BEGIN}\nold\n${END}\nb`, 'new'), 'a\nnew\nb');
});

test('a record without features is reported instead of failing the render', () => {
  const records = data();
  delete records.records[0].features;
  assert.match(validate(records, adapters).join('\n'), /records\[0\]: features must be an object/);
});

test('only host sessions count as builds run, and builds with a suffix still sort', () => {
  const records = data();
  // The newest record may be of a release that is not out, which counts for no build.
  const run = { ...records.records[0], craft: { ...records.records[0].craft, release: version } };
  records.records.push({ ...run, host: 'cursor', build: '2.0.1', check: 'bundled-command', mode: undefined },
    { ...run, host: 'claude', build: '2.1.400-beta' }, { ...run, host: 'claude', build: '2.1.9' });
  const section = render(records, version);
  assert.match(section, /\| \[Cursor\][^\n]*\| No recorded host run \|/);
  assert.match(section, /\| \[Claude Code\]\S+ \| [^|]+ \| [^|]+ \| 2\.1\.9, 2\.1\.319, [^|]*2\.1\.400-beta \|/);
});

test('regenerating keeps a CRLF guide in CRLF', () => {
  const doc = `a\r\n${BEGIN}\r\nold\r\n${END}\r\nb\r\n`;
  assert.equal(update(doc, 'one\ntwo'), 'a\r\none\r\ntwo\r\nb\r\n');
  assert.equal(update('a\n' + BEGIN + END + '\n', 'x'), 'a\nx\n');
});

// A session as the records keep it, for a host the real records say nothing about.
const session = (fields = {}) => ({
  host: 'cursor', build: '3.1.0', os: 'macOS', date: '2026-01-02', craft: { release: '1.0.0', revision: 'abcdef1' }, route: 'Overlay',
  check: 'host-session', mode: 'one-shot', features: {}, evidence: 'https://example.com/run', ...fields,
});
const withSessions = (...sessions) => ({ ...data(), records: sessions });
const section = (guide, name) => guide.split(`#### ${name} results\n`)[1].split(/\n###/)[0];
const enforcement = guide => guide.split('### Where the safety policy was seen to act')[1].split('\n### ')[0].split('\n').filter(line => line.startsWith('| '));

test('the support level keeps the promise apart from what was run', () => {
  const committed = { commitment: 'every-release' };
  const open = { commitment: 'none' };
  const run = session();
  assert.equal(supportLevel(committed, [run], '1.0.0'), 'Supported; run for 1.0.0 on 3.1.0');
  assert.equal(supportLevel(committed, [run], '1.1.0'), 'Supported; **not run yet for 1.1.0**, last for 1.0.0 on 3.1.0');
  assert.equal(supportLevel(committed, [], '1.0.0'), 'Supported; **not run yet for 1.0.0**');
  assert.equal(supportLevel(open, [session({ features: { session: 'worked' } })], '1.1.0'), 'Verified for 1.0.0 on 3.1.0 only');
  assert.equal(supportLevel(open, [], '1.0.0'), 'Built, not run');
});

test('a degraded session or one of a later candidate is no run of this release', () => {
  const committed = { commitment: 'every-release' };
  const degraded = session({ condition: 'runtime-missing' });
  const candidate = session({ craft: { release: '1.1.0', revision: 'abcdef1' } });
  assert.equal(supportLevel(committed, [degraded, candidate], '1.0.0'), 'Supported; **not run yet for 1.0.0**');
});

test('raising the version turns no older pass into a current one', () => {
  const guide = render(data(), '99.0.0');
  assert.doesNotMatch(guide, /run for 99\.0\.0/);
  assert.match(guide, /\| \[Claude Code\]\S+ \| Supported; \*\*not run yet for 99\.0\.0\*\*, last for/);
});

test('results keep their mode, release and build, and a later unobserved check is named', () => {
  const guide = section(render(withSessions(
    session({ features: { stop: 'worked', edit: 'worked' } }),
    session({ features: { edit: 'unverified' }, build: '3.2.0', craft: { release: '1.1.0', revision: 'abcdef1' } }),
    session({ features: { stop: 'failed' }, mode: 'interactive' }),
    session({ features: { policy: 'worked' }, condition: 'runtime-missing', enforcement: { 'tool-call': { event: 'delivered', result: 'refused' } } }),
  ), '1.1.0'), 'Cursor');
  assert.match(guide, /\| Feature \| One-shot \| Interactive \|/);
  assert.match(guide, /\| Turn-end review \| Worked \(1\.0\.0, 3\.1\.0\) \| \*\*Failed\*\* \(1\.0\.0, 3\.1\.0\) \|/);
  assert.match(guide, /\| Standards at an edit \| Worked \(1\.0\.0, 3\.1\.0\); unverified in 1\.1\.0 \| — \|/);
  assert.match(guide, /No recorded session has a result for: [^\n]*Safety policy/);
});

test('a failure outweighs a success of the same release and day, whatever their order', () => {
  const runs = [session({ features: { stop: 'failed' } }), session({ features: { stop: 'worked' } })];
  for (const records of [runs, runs.toReversed()])
    assert.match(section(render(withSessions(...records), '1.0.0'), 'Cursor'), /\| Turn-end review \| \*\*Failed\*\*/);
});

test('every host whose hooks can refuse a call has a row per execution path, observed or not', () => {
  const rows = enforcement(render(withSessions(), '1.0.0'));
  for (const host of ['Claude Code', 'Codex CLI', 'Copilot CLI', 'Cursor', 'Gemini CLI', 'Antigravity CLI', 'OpenCode'])
    assert.equal(rows.filter(row => row.startsWith(`| ${host} | Ordinary command |`) && row.includes('**Not observed in a host**')).length, 1, host);
  assert.equal(rows.filter(row => row.includes('Command inside a skill')).length, 1);
  assert.ok(!rows.some(row => /JetBrains|AGENTS/.test(row)));
});

test('a standalone adapter check never reads as the host delivering a command', () => {
  const check = session({ check: 'bundled-command', mode: undefined, enforcement: { wrapped: { result: 'refused' } } });
  const records = withSessions(check);
  assert.deepEqual(validate(records, adapters), []);
  const rows = enforcement(render(records, '1.0.0')).filter(row => row.startsWith('| Cursor | Wrapped'));
  assert.equal(rows.length, 2);
  assert.match(rows[0], /\*\*Not observed in a host\*\*/);
  assert.match(rows[1], /Standalone adapter check \| Not tested \| Refused/);
  check.enforcement.wrapped.event = 'delivered';
  assert.match(validate(records, adapters).join('\n'), /ran without the host, so no event can be claimed/);
});

test('a command the host ran without asking Craft is recorded as such', () => {
  const records = withSessions(session({ enforcement: { wrapped: { event: 'not-delivered', result: 'ran' } } }));
  assert.deepEqual(validate(records, adapters), []);
  assert.match(render(records, '1.0.0'), /\| Cursor \| Wrapped[^\n]*Host session \| Not delivered \| \*\*Ran\*\* \|/);
});

test('contradictory or incomplete policy observations and modes are rejected', () => {
  const problems = validate(withSessions(
    session({ mode: undefined }),
    session({ features: { policy: 'worked' } }),
    session({ enforcement: { 'tool-call': { event: 'not-delivered', result: 'refused' } } }),
    session({ enforcement: { 'tool-call': { event: 'delivered', result: 'not-reached' } } }),
    session({ enforcement: { 'inline-skill': { event: 'delivered', result: 'refused' } } }),
    session({ condition: 'tired' }),
  ), adapters);
  assert.equal(problems.length, 6, problems.join('\n'));
  assert.match(problems[0], /records\[0\]: mode must be one of/);
  assert.match(problems[1], /records\[1\]: a policy result needs the execution path/);
  assert.match(problems[2], /records\[2\].*contradicts event not-delivered/);
  assert.match(problems[3], /records\[3\].*contradicts event delivered/);
  assert.match(problems[4], /records\[4\]: inline-skill is not an execution path of cursor/);
  assert.match(problems[5], /records\[5\]: unknown condition tired/);
});

test('a limitation needs a known feature and public evidence, and every host a commitment', () => {
  const records = data();
  records.hosts.cursor.limitations = [{ feature: 'telepathy', text: 'x', evidence: 'https://github.com/a/b/blob/main/.internal/x.md' }];
  delete records.hosts.gemini.commitment;
  delete records.hosts.codex.limitations;
  const problems = validate(records, adapters).join('\n');
  assert.match(problems, /hosts\.cursor\.limitations\[0\]: unknown feature telepathy/);
  assert.match(problems, /hosts\.cursor\.limitations\[0\]: evidence must be a public https link/);
  assert.match(problems, /hosts\.gemini: commitment must be one of/);
  assert.match(problems, /hosts\.codex: limitations must be a list/);
});

test('a host with hooks says what an untrusted folder does to them, with its source', () => {
  const records = data();
  delete records.hosts.cursor.untrustedFolder;
  records.hosts.jetbrains.untrustedFolder = [{ hooks: 'overlay', effect: 'not-recorded' }];
  const [seen] = records.hosts.claude.untrustedFolder;
  records.hosts.claude.untrustedFolder = [{ ...seen, build: undefined }, { ...seen, evidence: undefined }, { ...seen, effect: 'fine' }];
  records.hosts.gemini.untrustedFolder[0].build = '0.74.1';
  records.hosts.codex.untrustedFolder = [{ hooks: 'plugin', effect: 'not-recorded' }];
  const problems = validate(records, adapters);
  assert.deepEqual(problems.map(problem => problem.split(': ')[0]).sort(), ['hosts.claude.untrustedFolder[0]', 'hosts.claude.untrustedFolder[1]',
    'hosts.claude.untrustedFolder[2]', 'hosts.cursor', 'hosts.gemini.untrustedFolder[0]', 'hosts.jetbrains']);
});

test('an untrusted folder reads as seen, documented or not recorded', () => {
  const records = data();
  records.hosts.cursor.untrustedFolder = [{ hooks: 'overlay', effect: 'not-recorded' }];
  const section = render(records, version), of = name => section.split(`#### ${name} results`)[1].split('\n#### ')[0];
  assert.match(of('Copilot CLI'), /Untrusted folder, project overlay hooks \(one-shot\):\*\* \*\*they do not run\*\*.*\(seen on [\d.]+, \d{4}-\d\d-\d\d; \[evidence\]/);
  assert.match(of('Gemini CLI'), /Untrusted folder, project overlay hooks:.*\(not tried; \[the host's documentation\]/);
  assert.match(of('Cursor'), /Untrusted folder, project overlay hooks:\*\* not recorded\.\n/);
  assert.doesNotMatch(of('JetBrains AI Assistant'), /Untrusted folder/);
});

test('a refusal in a trusted folder and a run in an untrusted one are separate rows', () => {
  const rows = render(data(), '99.0.0').split('\n').filter(line => line.startsWith('| Copilot CLI | Ordinary command |'));
  assert.ok(rows.some(row => /Folder not trusted .*Not delivered \| \*\*Ran\*\*/.test(row)), rows.join('\n'));
  assert.ok(rows.some(row => /One-shot \| Host session \| Delivered \| Refused/.test(row)), rows.join('\n'));
});

test('a fixed limitation stays listed for earlier releases, and an unreleased fix is still open', () => {
  const copilot = release => section(render(data(), release), 'Copilot CLI').split('Fixed, for readers on an earlier release:');
  assert.match(copilot('0.0.13')[1], /Until 0\.0\.13: \*\*Turn-end review[^\n]*issues\/337/);
  assert.match(copilot('0.0.12')[0], /\*\*Turn-end review[^\n]*issues\/337/);
});

test('install and first-use links name headings the guide has', () => {
  assert.deepEqual(missingAnchors(data(), read(DOC)), []);
  const records = data();
  records.hosts.cursor.example = 'no-such-heading';
  assert.match(missingAnchors(records, read(DOC)).join('\n'), /hosts\.cursor: example names no heading/);
});

test('limits the hook map states are listed without a hand-written entry', () => {
  const guide = render(data(), version);
  assert.match(section(guide, 'Gemini CLI'), /Guidance only\*\* when installed from the `gemini-extension` export/);
  assert.match(section(guide, 'Cursor'), /Prompt routing does not reach the model/);
  assert.match(section(guide, 'JetBrains AI Assistant'), /guidance only, and no safety policy is enforced/);
  assert.match(section(guide, 'Codex CLI'), /a safety rule that asks first refuses the call/);
  assert.doesNotMatch(section(guide, 'Claude Code'), /a safety rule that asks first refuses the call/);
});

test('a defect fixed before its release is no result of that release, and no pass either', () => {
  const broken = session({ features: { policy: 'failed' }, enforcement: { wrapped: { event: 'delivered', result: 'ran' } }, fixedIn: { policy: '1.0.0', wrapped: '1.0.0' } });
  const records = withSessions(broken);
  assert.deepEqual(validate(records, adapters), []);
  const guide = render(records, '1.0.0');
  assert.match(section(guide, 'Cursor'), /\| Safety policy \| Fixed in 1\.0\.0, not seen working since \(failed before that on 3\.1\.0\) \|/);
  assert.match(guide, /\| Cursor \| Wrapped[^\n]*\*\*Ran\*\* before the fix in 1\.0\.0; not seen since/);
  broken.fixedIn = { stop: '1.0.0' };
  assert.match(validate(records, adapters).join('\n'), /fixedIn\.stop names nothing this record saw go wrong/);
});

test('a command that ran is shown over a refusal of the same release and day', () => {
  const runs = ['refused', 'ran'].map(result => session({ enforcement: { 'tool-call': { event: 'delivered', result } } }));
  for (const records of [runs, runs.toReversed()])
    assert.match(render(withSessions(...records), '1.0.0'), /\| Cursor \| Ordinary command[^\n]*\*\*Ran\*\*/);
});

test('a working policy needs a path it worked on', () => {
  const problems = validate(withSessions(
    session({ features: { policy: 'worked' }, enforcement: {} }),
    session({ features: { policy: 'worked' }, enforcement: { 'tool-call': { event: 'delivered', result: 'ran' } } }),
  ), adapters);
  assert.match(problems.join('\n'), /records\[0\]: a policy result needs the execution path/);
  assert.match(problems.join('\n'), /records\[1\]: the policy did not work on a path/);
});

test('degraded, candidate and failed sessions do not make a host look verified', () => {
  const row = (record, release = '1.0.0') => render(withSessions(record), release).split('\n').find(line => line.startsWith('| [Cursor]'));
  for (const record of [session({ condition: 'runtime-missing' }), session({ craft: { release: '9.0.0', revision: 'abcdef1' } })])
    assert.match(row(record), /Built, not run[^\n]*No recorded host run \| — \|/);
  assert.match(row(session({ features: { session: 'failed' } })), /Run, nothing seen working/);
});

test('an app takes no result from another app, and documentation proves no safety policy', () => {
  const records = data();
  const local = records.surfaces.find(surface => surface.session);
  const others = records.surfaces.filter(surface => !surface.session);
  assert.ok(others.length);
  for (const { skills, craft, hooks: hook, policy } of others) for (const state of [skills, craft, hook, policy]) assert.ok(!['worked', 'failed'].includes(state));
  records.surfaces = [local, { ...others[0], policy: local.policy }, { ...others[0], craft: 'documented' }, { ...local, session: { ...local.session, build: '' } }];
  assert.deepEqual(validate(records, adapters).map(problem => problem.split(': ')[0]), ['surfaces[1]', 'surfaces[2]', 'surfaces[3]']);
});

test('a session in an app changes only the results by app', () => {
  const records = data();
  const other = splitApps(render({ ...records, surfaces: [] }, version));
  const shown = splitApps(render(records, version));
  assert.equal(other.apps, '');
  assert.match(shown.apps, /\| Claude Desktop, Code tab, local session \|.*\| Worked \| Worked \| Worked \| Worked \|/);
  assert.match(shown.apps, /\| claude\.ai chat.*Not loaded.*\| Unknown \| Documentation read/);
  assert.equal(shown.rest, other.rest);
});

function splitApps(section) {
  const [before, apps = ''] = section.split('### Results by app\n');
  const end = apps.indexOf('\n### ') + 1;
  return { apps: apps.slice(0, end), rest: before + apps.slice(end) };
}
