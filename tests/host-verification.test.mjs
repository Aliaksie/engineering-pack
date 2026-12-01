import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { BEGIN, CAPABILITIES, DOC, END, RECORDS, render, splice, update, validate } from '../tooling/host-verification.mjs';

const root = fileURLToPath(new URL('../', import.meta.url));
const read = file => fs.readFileSync(new URL(file, `file://${root}`), 'utf8');
const data = () => JSON.parse(read(RECORDS));
const adapters = Object.keys(JSON.parse(read(CAPABILITIES)));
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
  assert.match(section, /\| Gemini CLI \|[^\n]*\| No recorded host run \|/);
  assert.match(section, /\| JetBrains AI Assistant \|[^\n]*\| No recorded host run \|/);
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
  records.records.push({ ...records.records[0], host: 'cursor', build: '2.0.1', check: 'bundled-command' },
    { ...records.records[0], host: 'claude', build: '2.1.400-beta' }, { ...records.records[0], host: 'claude', build: '2.1.9' });
  const section = render(records, version);
  assert.match(section, /\| Cursor \|[^\n]*\| No recorded host run \|/);
  assert.match(section, /\| Claude Code \| [^|]+ \| [^|]+ \| 2\.1\.9, 2\.1\.319, 2\.1\.325, 2\.1\.333, 2\.1\.400-beta \|/);
});

test('regenerating keeps a CRLF guide in CRLF', () => {
  const doc = `a\r\n${BEGIN}\r\nold\r\n${END}\r\nb\r\n`;
  assert.equal(update(doc, 'one\ntwo'), 'a\r\none\r\ntwo\r\nb\r\n');
  assert.equal(update('a\n' + BEGIN + END + '\n', 'x'), 'a\nx\n');
});
