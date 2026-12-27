import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createHash } from 'node:crypto';
import { ADAPTERS } from '../tooling/build.mjs';
import { jobs, runStep, step, workflowNames, workflowText } from './workflow-steps.mjs';

const workflow = fs.readFileSync(new URL('../.github/workflows/release.yml', import.meta.url), 'utf8');
const exported = [...Object.keys(ADAPTERS), 'distribution'].sort();

test('release installs runtimes into and archives every export', () => {
  const loops = [...workflow.matchAll(/for target in ([^;]+); do/g)].map(match => match[1].trim().split(/\s+/).sort());
  assert.equal(loops.length, 2, 'expected native install and archive loops');
  for (const targets of loops) assert.deepEqual(targets, exported);
});

test('release checks published assets against the built files, not a fixed count', () => {
  assert.doesNotMatch(workflow, /\.assets \| length/);
  assert.doesNotMatch(workflow, /release-asset-count/);
  assert.match(workflow, /--jq '\.assets\[\]\.name'/);
  assert.match(workflow, /diff \.eval-results\/release-assets-expected \.eval-results\/release-assets-published/);
});

// The scripts below run on Linux and macOS runners; on Windows `bash` may resolve to another shell.
const posix = { skip: process.platform === 'win32' };
const digest = value => createHash('sha256').update(value).digest('hex');
// A status function in `if` lets a job run although a job it needs did not succeed.
const STATUS = /\b(always|cancelled|failure)\s*\(/;

test('the release and promotion jobs cannot run past a job that failed, was cancelled or never ran', () => {
  const release = jobs('release.yml');
  assert.deepEqual(release.release.needs.toSorted(), ['fast', 'hosts', 'native', 'security']);
  assert.deepEqual(release.promote.needs, ['release']);
  for (const [name, job] of Object.entries(release)) assert.doesNotMatch(job.if ?? '', STATUS, name);
  assert.doesNotMatch(jobs('promote.yml').promote.if, STATUS);
  // A skipped dependency check is allowed only where the fast gate, which runs it, is needed.
  assert.ok(release.security.needs.includes('fast'));
  assert.equal(jobs('fast.yml').dependencies.uses, './.github/workflows/dependencies.yml');
  // A job or step that may fail without failing its workflow would pass as a success.
  const called = ['release.yml', ...Object.values(release).map(job => job.uses), jobs('fast.yml').dependencies.uses, jobs('fast.yml').workflows.uses, 'promote.yml']
    .filter(Boolean).map(entry => path.basename(entry));
  for (const name of new Set(called)) assert.doesNotMatch(workflowText(name), /continue-on-error/, name);
});

test('the CI result waits for every job that decides it', () => {
  const ci = jobs('ci.yml');
  assert.deepEqual(ci.result.needs.toSorted(), Object.keys(ci).filter(name => !['result', 'publish'].includes(name)).sort());
  assert.equal(ci.result.if, 'always()');
  for (const name of ['package', 'publish']) assert.doesNotMatch(ci[name].if ?? '', STATUS, name);
});

test('the CI result fails on any job that did not succeed', posix, t => {
  const { run } = step('ci.yml', 'result', 'Require every job');
  const needed = jobs('ci.yml').result.needs, optional = ['native', 'security', 'package'];
  const decide = (runtime, changed = {}) => runStep(t, run, { env: { RUNTIME: runtime,
    RESULTS: JSON.stringify(Object.fromEntries(needed.map(name => [name, { result: changed[name] ?? 'success' }]))) } });
  assert.equal(decide('true').status, 0);
  for (const name of needed) for (const result of ['failure', 'cancelled', 'skipped']) {
    const decision = decide('true', { [name]: result });
    assert.equal(decision.status, 1, `${name} ${result}`);
    assert.match(decision.output, new RegExp(`${name}: ${result}`));
  }
  // Without runtime changes only the three runtime jobs may be skipped, and nothing may be cancelled.
  assert.equal(decide('false', Object.fromEntries(optional.map(name => [name, 'skipped']))).status, 0);
  for (const name of needed) {
    assert.equal(decide('false', { [name]: 'cancelled' }).status, 1, name);
    if (!optional.includes(name)) assert.equal(decide('false', { [name]: 'skipped' }).status, 1, name);
  }
});

test('only the named jobs may write, and those that write contents refuse other repositories and branches', () => {
  const writers = Object.fromEntries(workflowNames().flatMap(name => Object.entries(jobs(name))
    .filter(([, job]) => job.writes.length).map(([job, { writes }]) => [`${name} ${job}`, writes])));
  assert.deepEqual(writers, {
    'ci.yml publish': ['contents'],
    'ci.yml security': ['security-events'],
    'performance.yml measure': ['checks'],
    'release.yml promote': ['contents'],
    'release.yml release': ['attestations', 'contents', 'id-token'],
    'release.yml security': ['security-events'],
    'security.yml codeql': ['security-events'],
    'promote.yml promote': ['contents']
  });
  for (const name of workflowNames()) assert.match(workflowText(name), /^permissions:\n {2}contents: read\n/m, name);
  // `release.yml promote` only calls promote.yml, whose job carries the guard.
  for (const [name, job] of [['ci.yml', 'publish'], ['release.yml', 'release'], ['promote.yml', 'promote']]) {
    assert.match(jobs(name)[job].if, /^github\.repository == 'Aliaksie\/engineering-pack' && github\.ref == 'refs\/heads\/main'/, `${name} ${job}`);
  }
  assert.equal(jobs('release.yml').promote.uses, './.github/workflows/promote.yml');
  assert.match(workflowText('release.yml'), /^on:\n {2}workflow_dispatch:\npermissions:/m);
});

test('no job keeps checkout credentials or reads a stored secret on the release path', () => {
  for (const name of workflowNames()) {
    const text = workflowText(name);
    assert.equal([...text.matchAll(/persist-credentials: false$/gm)].length, [...text.matchAll(/uses: actions\/checkout@/g)].length, name);
    if (!['eval.yml', 'performance.yml'].includes(name)) assert.doesNotMatch(text, /secrets[.:]/, name);
  }
});

test('release assets that hold the job token are neither attested nor uploaded', posix, t => {
  const script = step('release.yml', 'release', 'Refuse the job token in release assets').run;
  const token = 'ghs_not_a_real_token', encoded = Buffer.from(`x-access-token:${token}`).toString('base64');
  const clean = { 'dist/claude/README.md': 'ok', '.eval-results/native/craft': 'ok', '.eval-results/release/PROVENANCE.txt': 'ok', '.eval-results/release-notes.md': 'ok' };
  const scan = (files, value = token) => runStep(t, script, { env: { GH_TOKEN: value }, files });
  assert.equal(scan(clean).status, 0);
  for (const file of Object.keys(clean)) for (const secret of [token, encoded]) {
    const result = scan({ ...clean, [file]: `before ${secret} after` });
    assert.equal(result.status, 1, file);
    assert.doesNotMatch(result.output, new RegExp(`${token}|${encoded}`));
  }
  // A scan that could not read everything, or had nothing to look for, is not a clean one.
  const { 'dist/claude/README.md': _, ...partial } = clean;
  assert.equal(scan(partial).status, 1);
  assert.equal(scan(clean, '').status, 1);
  const titles = [...workflowText('release.yml').matchAll(/^ {6}- name: (.+)$/gm)].map(match => match[1]);
  assert.ok(titles.indexOf('Refuse the job token in release assets') < titles.indexOf('Attest release artifacts'));
  assert.equal(step('release.yml', 'release', 'Upload recovery artifacts').if, "always() && steps.token-scan.outcome == 'success'");
});

test('evaluation results that hold the API key are not uploaded', posix, t => {
  const script = step('eval.yml', 'eval', 'Check results for the key').run;
  const scan = content => runStep(t, script, { env: { OPENAI_API_KEY: 'sk-not-a-real-key' }, files: { '.eval-results/harbor/trial/log.txt': content } });
  assert.equal(scan('clean').status, 0);
  assert.equal(scan('key=sk-not-a-real-key').status, 1);
  for (const title of ['Summarize', 'Upload results']) assert.match(step('eval.yml', 'eval', title).if, /steps\.leak\.outcome == 'success'/, title);
});

test('publishing the GitHub release stops before it is public when an asset is absent', posix, t => {
  const script = step('release.yml', 'release', 'Publish GitHub release').run;
  const publish = published => {
    const result = runStep(t, script, { env: { RELEASE_VERSION: '0.0.3', PUBLISHED: published },
      stubs: { gh: 'echo "$*" >> calls\nif [[ "$1 $2" == "release view" ]]; then printf \'%s\\n\' $PUBLISHED; fi' },
      files: { '.eval-results/release/a.tar.gz': 'a', '.eval-results/release/b.tar.gz': 'b' } });
    return { ...result, calls: fs.readFileSync(path.join(result.root, 'calls'), 'utf8') };
  };
  const complete = publish('b.tar.gz a.tar.gz');
  assert.equal(complete.status, 0, complete.output);
  assert.match(complete.calls, /release edit v0\.0\.3 --draft=false/);
  const short = publish('a.tar.gz');
  assert.notEqual(short.status, 0);
  assert.doesNotMatch(short.calls, /release edit/);
});

// Promote's download step against a stubbed release: real `sha256sum`, `awk`, `sed` and `tar`, and a
// `gh` that serves local files. `wc` is trimmed to the runner's bare count, which macOS pads.
function verifyRelease(t, { draft = 'false', unattested = '', tamper } = {}) {
  const { run } = step('promote.yml', 'promote', 'Download and verify release distribution');
  const archive = 'engineering-pack-0.0.3-distribution.tar.gz';
  const gh = `case "$1 $2" in
  "release view") echo "$DRAFT" ;;
  "release download") (cd "$ASSETS" && cp ${archive} SHA256SUMS PROVENANCE.txt "$OLDPWD") ;;
  "attestation verify") [[ "$3" != "$UNATTESTED" ]] ;;
  *) exit 2 ;;
esac`;
  const assets = runStep(t, `mkdir bundle && echo ok > bundle/README.md && tar -czf ${archive} -C bundle .`).root;
  const bytes = fs.readFileSync(path.join(assets, archive));
  const provenance = `Version: 0.0.3\nRelease revision: ${'a'.repeat(40)}\n`;
  const published = { [archive]: bytes, 'PROVENANCE.txt': provenance,
    SHA256SUMS: `${digest(bytes)}  ./${archive}\n${digest(provenance)}  PROVENANCE.txt\n` };
  tamper?.(published, archive);
  for (const name of [archive, 'PROVENANCE.txt', 'SHA256SUMS']) {
    if (published[name] === undefined) fs.rmSync(path.join(assets, name), { force: true });
    else fs.writeFileSync(path.join(assets, name), published[name]);
  }
  const result = runStep(t, `export RUNNER_TEMP="$PWD/temp" GITHUB_OUTPUT="$PWD/output"\nset -x\n${run}`, {
    env: { VERSION: '0.0.3', EXPECTED_STABLE: 'b'.repeat(40), GITHUB_REPOSITORY: 'owner/repository', ASSETS: assets, DRAFT: draft, UNATTESTED: unattested },
    stubs: { gh, git: 'exit 3', wc: 'PATH=/usr/bin:/bin command wc "$@" | tr -d " "' }
  });
  const output = path.join(result.root, 'output');
  // With `bash -e` the last command traced is the one that stopped the script.
  const last = result.output.split('\n').findLast(line => line.startsWith('+ '));
  return { ...result, last, outputs: fs.existsSync(output) ? fs.readFileSync(output, 'utf8') : '',
    extracted: fs.existsSync(path.join(result.root, 'temp/distribution/README.md')) };
}

test('promotion accepts a published release whose digests and attestations hold', posix, t => {
  const result = verifyRelease(t);
  assert.equal(result.status, 0, result.output);
  assert.equal(result.outputs, `revision=${'a'.repeat(40)}\nstable=${'b'.repeat(40)}\n`);
  assert.equal(result.extracted, true);
});

for (const [name, stoppedBy, options] of [
  ['a draft release', /^\+ test true = false$/, { draft: 'true' }],
  ['an archive that differs from its recorded digest', /^\+ sha256sum --check --strict selected$/,
    { tamper: (files, archive) => { files[archive] = Buffer.concat([files[archive], Buffer.from('x')]); } }],
  ['provenance that differs from its recorded digest', /^\+ sha256sum --check --strict selected$/,
    { tamper: files => { files['PROVENANCE.txt'] += 'Release revision: changed\n'; } }],
  ['checksums that omit the archive', /^\+ test 1 = 2$/, { tamper: files => { files.SHA256SUMS = files.SHA256SUMS.split('\n').slice(1).join('\n'); } }],
  ['an absent archive', /^\+ gh release download /, { tamper: (files, archive) => { delete files[archive]; } }],
  ['an unattested archive', /^\+ gh attestation verify engineering-pack-/, { unattested: 'engineering-pack-0.0.3-distribution.tar.gz' }],
  ['unattested provenance', /^\+ gh attestation verify PROVENANCE\.txt /, { unattested: 'PROVENANCE.txt' }]
]) test(`promotion refuses ${name} before extracting anything`, posix, t => {
  const result = verifyRelease(t, options);
  assert.notEqual(result.status, 0, result.output);
  assert.match(result.last, stoppedBy, result.output);
  assert.equal(result.outputs, '');
  assert.equal(result.extracted, false);
});
