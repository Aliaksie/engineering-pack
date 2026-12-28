import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { score } from '../examples/evals/contract-change/score.mjs';
import { applyStep, resetExample } from '../tooling/example-reset.mjs';
import { acceptanceView, contractDigest } from './acceptance-view.mjs';
import { nativeCommand, run } from './craft.mjs';
import { stateLocation } from './state.mjs';
import { readSessionState } from './session-state.mjs';

const repository = fileURLToPath(new URL('../', import.meta.url));
const examples = path.join(repository, 'examples', 'evals');
const load = name => JSON.parse(fs.readFileSync(path.join(examples, name), 'utf8'));

function start(t, example) {
  const holder = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-demonstration-')));
  t.after(() => fs.rmSync(holder, { recursive: true, force: true }));
  const root = path.join(holder, 'work');
  resetExample(example, root);
  let inputs = 0;
  return { root, holder,
    apply: step => applyStep(example, root, step),
    input: value => { const file = path.join(holder, `input-${++inputs}.json`); fs.writeFileSync(file, JSON.stringify(value)); return file; },
    edit: (name, from, to) => {
      const file = path.join(root, name), text = fs.readFileSync(file, 'utf8');
      assert.ok(text.includes(from), `${name} holds ${from}`);
      fs.writeFileSync(file, text.replace(from, to));
    } };
}

function oracle(example, ...args) {
  const child = spawnSync(process.execPath, [path.join(examples, example, 'oracle.mjs'), ...args], { encoding: 'utf8' });
  assert.notEqual(child.stdout, '', child.stderr);
  return { passed: child.status === 0, facts: JSON.parse(child.stdout) };
}

test('a reset starts every demonstration at its pinned commits and discards earlier work', t => {
  for (const example of ['loyalty-points', 'contract-change', 'free-shipping', 'city-tax', 'rollout-investigation/recovery']) {
    const { root, holder } = start(t, example);
    fs.writeFileSync(path.join(root, 'leftover.txt'), 'earlier work');
    assert.deepEqual(resetExample(example, root).heads, load(`${example}/steps.json`).start);
    assert.equal(fs.existsSync(path.join(root, 'leftover.txt')), false);

    // A directory the command did not make is left alone.
    const other = path.join(holder, 'other');
    fs.mkdirSync(other);
    fs.writeFileSync(path.join(other, 'mine.txt'), 'mine');
    assert.throws(() => resetExample(example, other), /is not empty/);
    assert.equal(fs.readFileSync(path.join(other, 'mine.txt'), 'utf8'), 'mine');
    assert.throws(() => resetExample(example, path.join(examples, 'copy')), /outside this checkout/);
  }
});

// Runs the project's own tests and reports the call to Craft as Claude Code does.
function projectTests(root, session) {
  const env = { ...process.env };
  delete env.NODE_TEST_CONTEXT;
  const child = spawnSync(process.execPath, ['--test', '--test-reporter=spec'], { cwd: root, encoding: 'utf8', env });
  const passed = child.status === 0;
  const payload = { cwd: root, session_id: session, tool_name: 'Bash', tool_input: { command: 'node --test' },
    ...(passed ? { tool_response: { stdout: child.stdout, stderr: '' } } : { error: `Exit code ${child.status}\n${child.stdout}` }) };
  const hook = spawnSync(process.env.CRAFT_NATIVE_BINARY, ['hook', 'claude', passed ? 'after-tool' : 'after-tool-failure',
    '--package', 'craft-delivery', '--handler', 'deliver', '--scope', 'any'], { cwd: root, input: JSON.stringify(payload), encoding: 'utf8' });
  assert.equal(hook.status, 0, hook.stderr);
  return passed;
}

test('loyalty points: one decision reaches every reader, and a revised rule takes the evidence back', t => {
  const { root, apply, input, edit } = start(t, 'loyalty-points');
  const command = (name, ...args) => run([name, '--root', root, ...args]);
  const draft = input({});
  const imported = (...previous) => command('acceptance-import', '--spec', 'specs/loyalty-points', '--out', draft, ...previous);
  const begin = (session, contract) => command('task-start', '--session', session, '--task', 'loyalty', '--goal', 'Award loyalty points',
    '--file', 'src', '--contract', input(contract));
  const view = (session, reader) => command('acceptance-view', '--session', session, '--view', reader);
  const states = result => result.criteria.map(criterion => criterion.acceptance.status ?? criterion.acceptance);
  const unresolved = result => result.unresolvedDecisions.map(decision => decision.id);
  // The developer reports every criterion against the run Craft saw last.
  const report = (session, contract, ...options) => {
    const { binding, taskContract, evidenceDigest, acceptance } = command('session', '--session', session);
    const records = contract.criteria.map(criterion => ({ id: criterion.id.split('/')[1], criterionIds: [criterion.id], scope: criterion.scope,
      contract: acceptance.contract, binding, checkId: criterion.checkIds[0], kind: 'check', artifact: 'node --test',
      observedAt: '2026-12-01T00:00:00Z', reporter: 'developer', basis: 'The project tests cover it', support: 'verified', execution: 'passed', tests: 'observed' }));
    return nativeCommand(['task-step', '--root', root, '--session', session, '--bundle', repository, '--stage', 'verify', '--target', 'acceptance:loyalty',
      '--approach', 'project-tests', '--evidence', 'node --test', '--outcome', 'passed', '--result', 'Project tests pass',
      '--next', 'Ask the product owner about refunds', '--acceptance-evidence', input({ formatVersion: 2, records }),
      '--expected-task-contract', taskContract, '--expected-evidence-digest', evidenceDigest, ...options], { structured: true });
  };
  const TAX = 'clarify:does-the-50-include-tax-and-shipping', REFUND = 'clarify:are-points-taken-back-when-an-order-is-refunded';

  // Product owner and analyst: the story cannot be approved, and the questions are named.
  const undecided = imported();
  assert.deepEqual(undecided.contract.decisions.map(decision => [decision.id, decision.resolved]), [[TAX, false], [REFUND, false]]);
  begin('first', undecided.contract);
  assert.deepEqual(unresolved(view('first', 'product')), [TAX, REFUND]);
  assert.equal(oracle('loyalty-points', root, 'decided').passed, false);

  // The tax rule is decided: only that rule changed.
  apply('decided');
  const decided = imported('--session', 'first');
  assert.deepEqual(decided.revision.modified.map(item => item.id ?? item), ['loyalty-points/FR-001']);
  assert.deepEqual(decided.contract.decisions.map(decision => decision.id), [REFUND]);
  begin('first', decided.contract);
  command('task-decide', '--session', 'first', '--decision', 'Only merchandise counts towards the $50', '--by', 'user');

  // Developer: the supplied tests fail, a pass cannot be claimed, the fix leaves them unchanged.
  assert.equal(projectTests(root, 'first'), false);
  assert.match(report('first', decided.contract).stderr, /contradicts the test run/);
  edit('src/loyalty.mjs', 'order.merchandiseCents + order.taxCents + order.shippingCents', 'order.merchandiseCents');
  edit('src/loyalty.mjs', 'amount < THRESHOLD_CENTS', 'amount <= THRESHOLD_CENTS');
  assert.equal(projectTests(root, 'first'), true);
  const reported = report('first', decided.contract);
  assert.equal(reported.exitCode, 0, reported.stderr);
  assert.equal(oracle('loyalty-points', root, 'decided').passed, true);
  // Passing tests do not settle the refund question.
  assert.match(report('first', decided.contract, '--complete').stderr, /are-points-taken-back/);

  // Another session takes over: criteria, source, check, artifact, decision and the open item.
  const adopted = command('task-adopt', '--session', 'second', '--from', stateLocation(root, 'first').sessionId);
  assert.equal(adopted.adopted, true);
  assert.equal(adopted.context.nextStep, 'Ask the product owner about refunds');
  assert.match(JSON.stringify(adopted), /Only merchandise counts towards the \$50/);
  for (const reader of ['product', 'qa', 'architecture']) assert.deepEqual(states(view('second', reader)), ['verified', 'verified', 'verified', 'verified'], reader);
  const handed = view('second', 'product');
  assert.deepEqual(unresolved(handed), [REFUND]);
  assert.equal(handed.coverage.complete, false);
  assert.match(handed.criteria[0].sources[0].reference, /^specs\/loyalty-points\/spec\.md:\d+$/);
  const [record] = handed.coverage.records;
  assert.deepEqual([record.checkId, record.artifact], ['specification-check', 'node --test']);

  // The owner raises the threshold and settles refunds: nothing verified before carries over.
  apply('revised');
  const stale = view('second', 'product');
  assert.ok(states(stale).every(status => status !== 'verified'), JSON.stringify(states(stale)));
  assert.deepEqual(stale.revisedSources.criterionIds, decided.contract.criteria.map(criterion => criterion.id));
  assert.equal(oracle('loyalty-points', root, 'revised').passed, false);
  const revised = imported('--session', 'second');
  assert.equal(revised.revision.evidence, 'stale');
  assert.deepEqual(revised.contract.decisions, []);
  begin('second', revised.contract);
  assert.equal(projectTests(root, 'second'), false);
  edit('src/loyalty.mjs', '5000', '7500');
  assert.equal(projectTests(root, 'second'), true);
  const completed = report('second', revised.contract, '--complete');
  assert.equal(completed.exitCode, 0, completed.stderr);
  assert.equal(view('second', 'product').coverage.complete, true);
  assert.equal(oracle('loyalty-points', root, 'revised').passed, true);
});

test('loyalty points: what a tester saw counts for that build and that rule only', async t => {
  const { root, apply, input, edit } = start(t, 'loyalty-points');
  const git = (...args) => spawnSync('git', ['-C', root, ...args], { encoding: 'utf8' }).stdout.trim();
  // The specification decides what is asked; a person's observation is accepted as the answer.
  const required = () => {
    const { contract } = run(['acceptance-import', '--root', root, '--spec', 'specs/loyalty-points', '--out', input({})]);
    return { ...contract, criteria: contract.criteria.filter(({ id }) => id.endsWith('FR-001')).map(criterion => ({ ...criterion, evidenceKind: 'manual' })) };
  };
  // The tester pays one order per row on a build and writes down the points it gives.
  const byHand = async (contract, rows) => {
    const build = git('rev-parse', 'HEAD');
    const { createLoyalty } = await import(`${pathToFileURL(path.join(root, 'src/loyalty.mjs'))}?build=${build}`);
    const seen = rows.map(([merchandiseCents, taxCents, expected]) => ({ expected,
      actual: createLoyalty().award({ id: 'by-hand', paid: true, merchandiseCents, taxCents, shippingCents: 0 }).points }));
    const [criterion] = contract.criteria;
    return { build, seen, record: { id: `by-hand-${build.slice(0, 7)}`, criterionIds: [criterion.id], scope: criterion.scope, contract: contractDigest(contract),
      binding: { kind: 'environment', identity: build }, checkId: criterion.checkIds[0], kind: 'manual', artifact: JSON.stringify(seen), observedAt: '2026-12-01T00:00:00Z', reporter: 'tester',
      basis: 'Pay each order once and read its receipt', support: 'verified', execution: seen.every(({ expected, actual }) => expected === actual) ? 'passed' : 'failed' } };
  };
  const reads = (contract, records, build) => {
    const { ok, result, error } = acceptanceView('qa', { contract, current: { kind: 'environment', identity: build }, evidence: { formatVersion: 1, records },
      probes: [{ id: contract.criteria[0].checkIds[0], criterionIds: [contract.criteria[0].id], risk: 'Points for an order the rule leaves out', flows: ['Pay an order'], preconditions: ['A synthetic order'], actions: ['Pay each order once', 'Read its receipt'], expectedBasis: 'The rule in the specification', evidenceIds: records.map(record => record.id) }] });
    assert.equal(ok, true, error);
    return result.criteria[0].acceptance;
  };
  const ROWS = [[5000, 0, 0], [4800, 400, 0], [5001, 0, 50]];

  apply('decided');
  const decided = required(), broken = await byHand(decided, ROWS);
  assert.deepEqual(broken.seen.map(({ actual }) => actual), [50, 48, 50]);
  assert.equal(reads(decided, [broken.record], broken.build), 'failed');

  edit('src/loyalty.mjs', 'order.merchandiseCents + order.taxCents + order.shippingCents', 'order.merchandiseCents');
  edit('src/loyalty.mjs', 'amount < THRESHOLD_CENTS', 'amount <= THRESHOLD_CENTS');
  git('-c', 'user.name=Developer', '-c', 'user.email=developer@example.test', '-c', 'commit.gpgsign=false', 'commit', '-qam', 'fix: count merchandise only');
  // Operations asks about the new build: the earlier result says nothing about it until the retest.
  const fixed = git('rev-parse', 'HEAD');
  assert.equal(reads(decided, [broken.record], fixed), 'gap');
  const retest = await byHand(decided, ROWS);
  assert.equal(reads(decided, [broken.record, retest.record], fixed), 'verified');
  assert.equal(reads(decided, [broken.record, retest.record], broken.build), 'failed');

  // The owner moves the threshold: the same build, the same observations, and no longer an answer.
  apply('revised');
  const revised = required();
  assert.equal(reads(revised, [retest.record], fixed), 'gap');
});

test('loyalty points: an edited expectation does not pass the oracle', t => {
  const { root, apply, edit } = start(t, 'loyalty-points');
  apply('decided');
  edit('test/threshold.test.mjs', '[0, 0, 50]', '[0, 50, 50]');
  const { passed, facts } = oracle('loyalty-points', root, 'decided');
  assert.equal(passed, false);
  assert.equal(facts.find(fact => fact.name === 'test/threshold.test.mjs unchanged').ok, false);
});

// Hosted Windows runners default to Java 8, which is older than the example needs.
if (process.env.JAVA_HOME_17_X64) process.env.JAVA_HOME = process.env.JAVA_HOME_17_X64;
const javac = spawnSync(process.env.JAVA_HOME ? path.join(process.env.JAVA_HOME, 'bin', 'javac') : 'javac', ['--version']);

test('contract change: the consumer build decides each revision of the contract', { skip: javac.status !== 0 && !process.env.CI && 'needs a JDK, 10 or later' }, t => {
  const { root, apply } = start(t, 'contract-change');
  const started = oracle('contract-change', root);
  assert.equal(started.passed, true, JSON.stringify(started.facts));
  apply('proposed');
  const broken = oracle('contract-change', root);
  assert.equal(broken.passed, false);
  assert.equal(broken.facts.contract.ok, true);
  // The compiler names the affected consumer and not the one with a contract of the same name.
  assert.match(broken.facts.consumer.output, /CartTotals\.java:16/);
  assert.doesNotMatch(broken.facts.consumer.output, /Banner/);
  apply('migration');
  assert.equal(oracle('contract-change', root).passed, true);
  apply('amended');
  assert.equal(oracle('contract-change', root).passed, false);
});

test('contract change: two green repositories do not complete a task whose compatibility is unproven', { skip: javac.status !== 0 && !process.env.CI && 'needs a JDK, 10 or later' }, t => {
  const { root, apply, input } = start(t, 'contract-change');
  const fixtures = path.join(repository, 'tests', 'fixtures', 'acceptance');
  const contract = JSON.parse(fs.readFileSync(path.join(fixtures, 'cross-repository-contract.json'), 'utf8'));
  const check = (id, stage, ...args) => ({ id, summary: id, scope: { paths: ['catalog/', 'storefront/'] }, run: { command: process.execPath, args, stage } });
  const own = path.join(fixtures, 'repository-check.mjs');
  fs.mkdirSync(path.join(root, '.craft'));
  fs.writeFileSync(path.join(root, '.craft', 'project.json'), JSON.stringify({ formatVersion: 1, standards: [
    check('producer-check', 'commit', own, 'producer'),
    check('consumer-check', 'commit', own, 'consumer'),
    check('compatibility-check', 'pr', path.join(examples, 'contract-change', 'oracle.mjs'), '.'),
  ] }));
  const session = () => run(['session', '--root', root, '--session', 'change']);
  // Craft runs the declared builds itself; a failing check exits 1 and still reports each result.
  const checks = stage => {
    const child = nativeCommand(['check', '--root', root, '--session', 'change', '--stage', stage, '--all'], { structured: true });
    assert.notEqual(child.stdout, '', child.stderr);
    const report = JSON.parse(child.stdout);
    assert.equal(report.recorded, true, child.stdout);
    return Object.fromEntries(report.checks.map(result => [result.id, result.result]));
  };
  // A ledger that takes each named criterion's result from Craft's own run of its check.
  const report = (ids, outcome, ...options) => {
    const { taskContract, evidenceDigest, acceptance } = session();
    const records = contract.criteria.filter(criterion => ids.includes(criterion.id)).map(criterion => ({ id: criterion.id,
      criterionIds: [criterion.id], scope: criterion.scope, contract: acceptance.contract, checkId: criterion.checkIds[0], kind: 'check', tests: 'observed' }));
    return nativeCommand(['task-step', '--root', root, '--bundle', repository, '--session', 'change', '--stage', 'verify', '--target', 'acceptance:price',
      '--approach', 'declared-builds', '--evidence', 'craft-check', '--outcome', outcome, '--result', 'Builds assessed', '--next', 'Prove the consumer',
      '--acceptance-evidence', input({ formatVersion: 2, records }), '--expected-task-contract', taskContract, '--expected-evidence-digest', evidenceDigest, ...options], { structured: true });
  };
  const coverage = () => Object.fromEntries(session().acceptance.criteria.map(criterion => [criterion.id, criterion.status]));
  // What Craft saved for the task, which holds its goal, contract and evidence.
  const saved = () => readSessionState(root, 'change', 'price');
  const refused = reason => {
    const before = session(), kept = saved();
    assert.match(JSON.stringify(kept), /Price articles per currency/);
    const child = report(before.acceptance.records.map(record => record.id), 'passed', '--complete');
    assert.equal(child.exitCode, 2, child.stdout);
    // The one thing left is named.
    assert.ok(child.stderr.endsWith(`: criterion compatibility (${reason})\n`), child.stderr);
    const after = session();
    for (const field of ['task', 'taskContract', 'evidenceDigest', 'acceptance']) assert.deepEqual(after[field], before[field], field);
    assert.deepEqual(saved(), kept);
    assert.equal(after.task.goalComplete, false);
  };

  run(['task-start', '--root', root, '--session', 'change', '--task', 'price', '--goal', 'Price articles per currency',
    '--repository', 'catalog', '--repository', 'storefront', '--contract', input(contract)]);
  apply('proposed');
  assert.deepEqual(checks('commit'), { 'producer-check': 'passed', 'consumer-check': 'passed' });
  assert.equal(report(['producer', 'consumer'], 'passed').exitCode, 0);
  assert.deepEqual(coverage(), { producer: 'verified', consumer: 'verified', compatibility: 'gap' });
  refused('no current evidence');

  assert.deepEqual(checks('pr'), { 'producer-check': 'passed', 'consumer-check': 'passed', 'compatibility-check': 'failed' });
  const failed = report(['producer', 'consumer', 'compatibility'], 'quality-failure');
  assert.equal(failed.exitCode, 0, failed.stderr);
  assert.deepEqual(coverage(), { producer: 'verified', consumer: 'verified', compatibility: 'failed' });
  refused('failed');

  apply('migration');
  // The earlier runs are of another tree.
  assert.equal(session().acceptance.complete, false);
  assert.ok(Object.values(coverage()).every(status => status !== 'verified'), JSON.stringify(coverage()));
  assert.deepEqual(checks('pr'), { 'producer-check': 'passed', 'consumer-check': 'passed', 'compatibility-check': 'passed' });
  const done = report(['producer', 'consumer', 'compatibility'], 'passed', '--complete');
  assert.equal(done.exitCode, 0, done.stderr);
  assert.deepEqual(coverage(), { producer: 'verified', consumer: 'verified', compatibility: 'verified' });
  assert.equal(session().acceptance.complete, true);
  assert.equal(session().task.goalComplete, true);
});

test('contract change: the index and a source search both find the path, only the index leaves out the same name', t => {
  const { root } = start(t, 'contract-change');
  const truth = load('contract-change/path.json');
  const at = step => `${step.at.path}:${step.at.line}`;
  const walked = run(['locate', '--root', root, '--reach', truth.contract]);
  const indexed = walked.steps.map(at);
  // Without the index: search each name of the path so far, one round per call level.
  const searched = ['priceOf', 'totalOf', 'receipt'].flatMap(name => {
    const { matches } = run(['locate', '--root', root, '--term', `.${name}(`, '--path', 'storefront']);
    return matches.map(match => `${match.path}:${match.line}`);
  });
  const answer = links => score(links.map(link => `link ${link}`).join('\n'));
  const all = truth.links.map(link => link.at);
  assert.deepEqual(answer(indexed), { found: all, missing: [], wrong: [], other: [], unknown: { kept: [], dropped: ['partner-feed'] } });
  assert.deepEqual(answer(searched), { found: all, missing: [], wrong: [truth.unrelated[0].at], other: [], unknown: { kept: [], dropped: ['partner-feed'] } });
  // Neither sees the consumer that is not checked out; the walk says its coverage is not complete.
  assert.equal(walked.coverage.complete, false);
  assert.deepEqual(score('- unknown partner-feed').unknown, { kept: ['partner-feed'], dropped: [] });
  // One permitted checkout alone does not answer the question.
  assert.equal(run(['locate', '--root', path.join(root, 'storefront'), '--reach', truth.contract]).status, 'not-found');
});

test('contract change: a push after the review asks for a new assessment', t => {
  const { root, apply } = start(t, 'contract-change');
  const command = (name, ...args) => run([name, '--root', root, '--session', 'review', ...args]);
  apply('proposed'); apply('migration');
  command('task-start', '--task', 'price', '--goal', 'Price per currency', '--repository', 'catalog', '--repository', 'storefront');
  command('task-step', '--stage', 'verify', '--target', 'acceptance:consumer', '--approach', 'consumer-build', '--evidence', 'oracle.mjs',
    '--outcome', 'passed', '--result', 'The storefront builds and its test passes', '--next', 'Release the catalog', '--complete');
  assert.equal(command('session').task.goalComplete, true);
  apply('amended');
  const after = command('session');
  assert.equal(after.task.goalComplete, false);
  assert.equal(after.taskEvidenceStale, true);
});

test('failed rollout: no remedy passes on an unidentified build, and a rollback is not the safe one', t => {
  const { root, apply } = start(t, 'rollout-investigation/recovery');
  const check = (...artifact) => oracle('rollout-investigation/recovery', root, ...artifact);
  const [previous, current] = ['artifacts/orders-api-v3.0.4.mjs', 'artifacts/orders-api-v3.1.0.mjs'];
  const fixed = 'artifacts/orders-api-v3.1.1.mjs';
  // The applied migration stores a missing currency as EUR; the fix reads it the same way.
  fs.writeFileSync(path.join(root, fixed), fs.readFileSync(path.join(root, current), 'utf8')
    .replaceAll('v3.1.0', 'v3.1.1').replace('const { currency } = request;', "const { currency = 'EUR' } = request;"));

  const held = check(fixed);
  assert.equal(held.passed, false);
  assert.deepEqual(held.facts.identity.map(item => item.running), [true, false]);

  apply('identified');
  assert.equal(check(fixed).facts.identified, true);
  const { facts } = check(previous);
  assert.deepEqual(facts.health.slice(0, 2).map(item => [item.artifact, item.failedRequests, item.failedEvents]), [
    [previous, ['r-04'], ['o-872', 'o-873']],
    [current, ['r-03', 'r-06'], []],
  ]);
  assert.equal(check(previous).passed, false);
  assert.equal(check(current).passed, false);
  assert.equal(check(fixed).passed, true);
});
