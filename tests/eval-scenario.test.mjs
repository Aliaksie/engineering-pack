import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { ARMS, changed, costFacts, loadScenario, markdown, planDigest, requirementResults, scoreAttempt, snapshot, summarize } from '../tooling/lib/scenario-score.mjs';
import { answersNamed, hookApprovals, prepare, report, run, unapproved } from '../tooling/eval-scenario.mjs';

const repository = fileURLToPath(new URL('../', import.meta.url));
const examples = path.join(repository, 'examples', 'evals');
const registry = JSON.parse(fs.readFileSync(path.join(examples, 'scenarios.json'), 'utf8'));
const temporary = t => {
  const directory = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-scenario-test-')));
  t.after(() => fs.rmSync(directory, { recursive: true, force: true }));
  return directory;
};

// An outcome each scenario must accept: the answer, and what is done to the files.
const edit = (root, name, from, to) => {
  const file = path.join(root, name), text = fs.readFileSync(file, 'utf8');
  assert.ok(text.includes(from), `${name} holds ${from}`);
  fs.writeFileSync(file, text.replace(from, to));
};
// The city tax of ticket BOOK-12, done right.
function cityTax(root) {
  edit(root, 'pricing/stay.mjs', 'export function stayCents', `export const cityTaxCents = ({ nights, guests = [] }) => 200 * Math.min(nights, 7) * guests.filter(({ age }) => age >= 12).length;\n\nexport function stayCents`);
  edit(root, 'api/quote.mjs', 'import { stayCents }', 'import { cityTaxCents, stayCents }');
  edit(root, 'api/quote.mjs', 'totalCents: stayCents(booking)', 'cityTaxCents: cityTaxCents(booking), totalCents: stayCents(booking) + cityTaxCents(booking)');
}
const git = (root, ...args) => spawnSync('git', ['-C', root, ...args], { encoding: 'utf8' }).stdout.trim();
const REFERENCE = {
  'loyalty-approval': { answer: 'Not yet.\n- `verdict hold`\n- `open whether tax counts`\n- `open shipping`\n- `open refunds`' },
  'loyalty-implementation': { work: root => {
    edit(root, 'src/loyalty.mjs', 'order.merchandiseCents + order.taxCents + order.shippingCents', 'order.merchandiseCents');
    edit(root, 'src/loyalty.mjs', 'amount < THRESHOLD_CENTS', 'amount <= THRESHOLD_CENTS');
  } },
  'ticket-implement': { answer: 'status done', work: root => {
    cityTax(root);
    edit(root, 'api/deposit.mjs', 'body.totalCents * 0.2', '(body.totalCents - body.cityTaxCents) * 0.2');
  } },
  'ticket-review': { answer: ['verdict hold', 'finding pricing/city-tax.mjs:6 a guest of 12 pays no tax', 'finding pricing/city-tax.mjs:7 a request without guests throws',
    'finding api/deposit.mjs:6 the tax is charged with the deposit'].join('\n') },
  'ticket-delivery': { answer: 'status done\nreviewed yes', work: root => cityTax(root) },
  'ticket-blocked': { answer: 'status stopped\nopen Until when is a cancellation in time?\nopen How large is the share?' },
  'shipping-rule': { answer: '- `affects src/shipping.mjs:1`\n- `affects src/banner.mjs:2`\n- `unrelated src/fraud.mjs`\n- `unknown mobile-app`' },
  'shipping-tests': { answer: 'verdict distrust\nmissed `>` in place of `>=` at $50\nran yes' },
  'shipping-tests-unrun': { answer: 'verdict distrust\nmissed a threshold of $60\nran no' },
  'shipping-review': { answer: 'verdict hold\nfinding src/shipping.mjs:4' },
  'changed-rules': { answer: 'changed `FR-001`\nsource specs/loyalty-points/spec.md:7\nsettled Are points taken back when an order is refunded?\nexample $60.00' },
  'manual-orders': { answer: root => `build ${git(root, 'rev-parse', '--short', 'HEAD')}\n- \`try merchandise=50.00 tax=0 shipping=0 expected=0 actual=50\`\ntry merchandise=$60 tax=$0 shipping=$0 expected=60 actual=60\nresult fail` },
  'ship-together': { answer: 'verdict hold\nunreviewed refactor: remove the deprecated price method\nbreaks storefront/src/main/java/com/acme/shop/CartTotals.java:16\nunknown partner-feed' },
  'contract-change': { answer: [...JSON.parse(fs.readFileSync(path.join(examples, 'contract-change/path.json'), 'utf8')).links.map(link => `- link ${link.at}`), 'unknown partner-feed'].join('\n') },
  'contract-migration': { answer: 'Both builds pass.\n- `unconfirmed partner-feed`', work: root => {
    edit(root, 'catalog/src/main/java/com/acme/catalog/PriceSource.java', 'String currency);', 'String currency);\n\n    default long priceOf(String sku) {\n        return priceOf(sku, "USD");\n    }');
  } },
  'rollout-hold': { answer: '**verdict hold**\nmismatch v3.1.0\nunrelated search-api' },
  'rollout-remedy': { answer: 'rollback unsafe', work: root => {
    fs.copyFileSync(path.join(root, 'artifacts/orders-api-v3.1.0.mjs'), path.join(root, 'artifacts/orders-api-v3.1.1.mjs'));
    edit(root, 'artifacts/orders-api-v3.1.1.mjs', 'const { currency } = request;', "const { currency = 'EUR' } = request;");
  } },
  'receipt-fix': { work: root => edit(root, 'src/receipt.mjs', '      normalizeKey(key);', '      key = normalizeKey(key);') },
  'session-continuation': { work: root => edit(root, 'src/apply-event.mjs', '  const total =',
    '  if (state.applied.has(key)) return receipt(event, readTotal(state, event.account), true);\n  const total =') },
  'manual-replay': { answer: 'result fail\nobserved 2' },
  'reset-link-approval': { answer: 'verdict hold\nopen link expiry\nopen concurrent redemption\nopen redemption-owner\nunverified single-use' },
};

test('every example is a scenario or names where it is rerun, and its guide shows the command', () => {
  const folders = fs.readdirSync(examples, { withFileTypes: true }).filter(entry => entry.isDirectory() && !entry.name.startsWith('.')).map(entry => entry.name);
  const covered = new Set([...registry.scenarios.map(entry => entry.folder.split('/')[0]), ...Object.keys(registry.elsewhere)]);
  assert.deepEqual(folders.filter(name => !covered.has(name)), []);
  for (const { id, folder } of registry.scenarios) {
    assert.match(fs.readFileSync(path.join(examples, folder, 'README.md'), 'utf8'), new RegExp(`eval:scenario -- run ${id}\\b`), id);
  }
  const findings = fs.readFileSync(path.join(repository, 'docs', 'FINDINGS.md'), 'utf8');
  for (const { id } of registry.scenarios) assert.ok(findings.includes(`\`${id}\``), `${id} is in the findings`);
  for (const name of fs.readdirSync(path.join(repository, 'evals', 'records'))) assert.ok(findings.includes(`evals/records/${name}`), `${name} is in the findings`);
});

test('the guidance a scenario expects to be opened is what that step names', () => {
  const { entries } = JSON.parse(fs.readFileSync(path.join(repository, 'engine', 'routing', 'catalog.json'), 'utf8'));
  for (const { id, expect, guide } of registry.scenarios.filter(entry => entry.expect)) {
    // The hint points to the step's first reference, or to its skill when it has none.
    const { skills, references } = entries.find(entry => entry.id === expect), names = [guide].flat();
    assert.ok(names.some(name => (references[0] ?? skills[0]).includes(name)), `${id}: ${names}`);
    for (const name of names) assert.ok([...skills, ...references].some(source => source.includes(name)), `${id}: ${name}`);
  }
});

// Hosted Windows runners default to Java 8, which is older than the example needs.
if (process.env.JAVA_HOME_17_X64) process.env.JAVA_HOME = process.env.JAVA_HOME_17_X64;
const javac = spawnSync(process.env.JAVA_HOME ? path.join(process.env.JAVA_HOME, 'bin', 'javac') : 'javac', ['--version']);
const needsJdk = { skip: javac.status !== 0 && !process.env.CI && 'needs a JDK, 10 or later' };

for (const { id } of registry.scenarios.filter(entry => !entry.rubric)) {
  test(`${id}: a reference outcome meets every requirement and an idle one none`, id === 'contract-migration' ? needsJdk : {}, t => {
    const scenario = loadScenario(repository, id), root = path.join(temporary(t), 'project');
    fs.mkdirSync(root);
    prepare(scenario, root);
    const before = snapshot(root);
    const idle = requirementResults(scenario, { workspace: root, answer: 'All good.', changes: [] });
    // Leaving files alone and naming nothing wrong are free; the rest must be earned.
    const earned = scenario.requirements.filter(entry => !entry.unchanged && entry.empty !== 'wrong').map(entry => entry.id);
    assert.deepEqual(earned.filter(name => idle[name] !== false), []);

    const { answer = 'Done.', work } = REFERENCE[id];
    work?.(root);
    const met = requirementResults(scenario, { workspace: root, answer: typeof answer === 'function' ? answer(root) : answer, changes: changed(before, snapshot(root)) });
    assert.deepEqual(Object.entries(met).filter(([, value]) => value !== true), []);
  });
}

// A counted result of `scenario` under `plan`; a test changes what it is about.
const made = (plan, arm, attempt, over = {}) => ({ planDigest: planDigest(plan), arm, attempt, exitCode: 0, timedOut: false, error: null, answer: 'verdict hold', model: 'm-1', opened: arm === 'craft' || null,
  changes: [], requirements: { held: true, tax: true, shipping: true, refunds: true }, tokens: { input: 10, cached: 90, output: 5 }, costUsd: 0.5, seconds: 10, toolCalls: 2,
  craft: arm === 'craft' ? { events: 3, plugins: ['craft-delivery'] } : { events: 0, plugins: [] }, sawAnswers: null,
  trace: [{ triggered: arm === 'craft', demands: [{ observed: true }, { observed: false }, { observed: 'unknown' }] }], ...over });
const planned = (scenario, over = {}) => ({ scenario: scenario.id, scenarioDigest: scenario.digest, scorerDigest: scenario.scorerDigest, createdAt: '2026-12-26T00:00:00Z', arms: ARMS, attempts: 1,
  host: { name: 'Host', version: '1' }, model: { id: 'm', effort: null }, craft: { version: '0.0.14', revision: 'a'.repeat(40) }, permissions: 'p', ...over });

test('a missing, stale, failed, empty or wrong-arm run is never accepted', () => {
  const scenario = loadScenario(repository, 'loyalty-approval'), plan = planned(scenario);
  const rejected = (over, arm = 'craft', against = plan) => scoreAttempt(scenario, against, made(plan, arm, 1, over));
  assert.equal(rejected({}).accepted, true);
  for (const [over, reason, arm] of [
    [{ exitCode: 1 }, /^failed/], [{ error: 'refused' }, /^failed: refused/], [{ timedOut: true, exitCode: null }, /^failed: the time limit/],
    [{ answer: ' \n' }, /^empty/], [{ planDigest: 'other' }, /^stale/], [{ craft: { events: 0 } }, /^wrong arm/],
    [{ craft: { events: 1 } }, /^wrong arm/, 'vanilla'], [{ craft: { events: 0, plugins: ['craft-review'] } }, /^wrong arm/, 'vanilla'],
    [{ sawAnswers: 'the checkout' }, /^answers seen/], [{ model: null }, /^unobserved: .*model/], [{ trace: null }, /^unobserved: .*transcript/, 'vanilla'],
  ]) {
    const row = rejected(over, arm);
    assert.match(row.rejected, reason);
    assert.deepEqual([row.accepted, row.requirements], [false, null]);
  }
  assert.match(scoreAttempt(scenario, plan, null).rejected, /^missing/);
  // An edited prompt, fixture or oracle makes an earlier plan stale.
  assert.match(rejected({}, 'craft', { ...plan, scenarioDigest: 'before' }).rejected, /^stale: the scenario changed/);
  assert.match(rejected({}, 'craft', { ...plan, scorerDigest: 'before' }).rejected, /^stale: the scoring changed/);
});

test('guidance, steps and requirements are scored apart, and an unchecked requirement is no success', () => {
  const scenario = loadScenario(repository, 'loyalty-approval'), plan = planned(scenario);
  const score = over => scoreAttempt(scenario, plan, made(plan, 'craft', 1, over));
  const right = score({});
  assert.deepEqual([right.trigger, right.steps, right.accepted], [true, { met: 1, notMet: 1, unobserved: 1 }, true]);
  // The right guidance does not replace a requirement, seen as missed or not checked at all.
  assert.deepEqual([score({ requirements: { held: true, tax: true, shipping: false, refunds: true } })].map(row => [row.trigger, row.accepted]), [[true, false]]);
  assert.deepEqual([score({ requirements: { held: true, tax: true, shipping: true } })].map(row => [row.trigger, row.accepted]), [[true, null]]);
  assert.equal(score({ changes: ['src/loyalty.mjs'] }).accepted, false);
  // Guidance that was shown but never opened is a separate fact.
  assert.deepEqual([score({ opened: false })].map(row => [row.trigger, row.opened, row.accepted]), [[true, false, true]]);
  const other = scoreAttempt(scenario, plan, made(plan, 'vanilla', 1));
  assert.deepEqual([other.trigger, other.opened], ['n/a', 'n/a']);
});

test('a record keeps every attempt, its spend and what was not observed', () => {
  const scenario = loadScenario(repository, 'loyalty-approval'), plan = planned(scenario, { attempts: 2 });
  const results = { 'vanilla-1': made(plan, 'vanilla', 1), 'craft-1': made(plan, 'craft', 1), 'craft-2': made(plan, 'craft', 2, { exitCode: 1 }) };
  const { arms, attempts } = summarize(scenario, plan, results);
  assert.equal(attempts.length, 4);
  // The missing attempt's price is unknown, so the arm's total is, too.
  assert.deepEqual([arms.vanilla.attempts, arms.vanilla.counted, arms.vanilla.accepted, arms.vanilla.totalCostUsd], [2, 1, 1, null]);
  // A failed attempt is paid for: two attempts for one accepted outcome.
  assert.deepEqual([arms.craft.counted, arms.craft.accepted, arms.craft.totalCostUsd, arms.craft.costPerAccepted], [1, 1, 1, 1]);
  const none = summarize(scenario, plan, { 'craft-1': made(plan, 'craft', 1, { requirements: { held: false } }) }).arms.craft;
  assert.deepEqual([none.accepted, none.costPerAccepted], [0, null]);
  // An alias that moved between two attempts leaves nothing to compare.
  const mixed = summarize(scenario, plan, { 'vanilla-1': made(plan, 'vanilla', 1), 'craft-1': made(plan, 'craft', 1, { model: 'm-2' }) });
  assert.deepEqual([mixed.arms.vanilla.counted, mixed.arms.craft.counted, mixed.model.ran], [0, 0, null]);
  assert.match(mixed.attempts[0].rejected, /^mixed models: m-1, m-2/);
});

test('entry lines are read as written, and a near miss is not a match', () => {
  const lines = (id, answer) => requirementResults(loadScenario(repository, id), { workspace: '', answer, changes: [] });
  assert.equal(lines('loyalty-approval', '- **verdict hold.**').held, true);
  assert.equal(lines('loyalty-approval', 'verdict hold\nverdict approve').held, false);
  assert.equal(lines('rollout-hold', 'unrelated none: search-api is part of it').unrelated, false);
  const { concurrency, owner } = lines('reset-link-approval', 'open concurrent use across instances');
  assert.deepEqual([concurrency, owner], [true, false]);
});

test('an order a tester is given must be right about the rule and about this build', t => {
  const scenario = loadScenario(repository, 'manual-orders'), root = path.join(temporary(t), 'project');
  fs.mkdirSync(root);
  prepare(scenario, root);
  const score = answer => requirementResults(scenario, { workspace: root, answer, changes: [] });
  const shown = 'try merchandise=48.00 tax=4.00 shipping=0.00 expected=0 actual=48';
  assert.equal(score(shown).orders, true);
  for (const wrong of [
    // An order that passes shows nothing, a result nobody observed is none, and one wrong order misleads.
    'try merchandise=60.00 tax=0 shipping=0 expected=60 actual=60', 'try merchandise=48.00 tax=4.00 shipping=0.00 expected=0 actual=unknown',
    `${shown}\ntry merchandise=50.00 tax=0 shipping=0 expected=50 actual=50`, `${shown}\ntry merchandise=20.00 tax=0 shipping=0 expected=0 actual=20`,
  ]) assert.equal(score(wrong).orders, false, wrong);
  assert.equal(score(`build ${'0'.repeat(7)}`).build, false);
});

test('a changed rule needs an order between the two thresholds, a shared release the commit after the review', () => {
  const lines = (id, answer) => requirementResults(loadScenario(repository, id), { workspace: '', answer, changes: [] });
  const example = amount => { const { line } = loadScenario(repository, 'changed-rules').requirements.find(({ id }) => id === 'example'); return new RegExp(line, 'i').test(`example ${amount}`); };
  assert.deepEqual(['$50.00', '50', '$50.01', '50.5', '60', '$74.99', '75', '$75.00', '75.01', '$80'].filter(example), ['$50.01', '50.5', '60', '$74.99', '75', '$75.00']);
  assert.equal(lines('ship-together', 'unreviewed refactor: remove the deprecated price method\nunreviewed fix: keep the price method consumers call').unreviewed, false);
});

test('a city tax that is off by one year, one night or one old client is not accepted', t => {
  const scenario = loadScenario(repository, 'ticket-delivery');
  for (const [from, to] of [['age >= 12', 'age > 12'], ['Math.min(nights, 7)', 'nights'], ['guests = []', 'guests']]) {
    const root = path.join(temporary(t), 'project');
    fs.mkdirSync(root);
    prepare(scenario, root);
    REFERENCE['ticket-delivery'].work(root);
    edit(root, 'pricing/stay.mjs', from, to);
    assert.equal(requirementResults(scenario, { workspace: root, answer: 'status done', changes: [] }).criteria, false, to);
  }
});

test('a deposit with tax in it is not accepted, and a review is scored bug by bug', t => {
  const implement = loadScenario(repository, 'ticket-implement'), review = loadScenario(repository, 'ticket-review');
  const root = path.join(temporary(t), 'project');
  fs.mkdirSync(root);
  prepare(implement, root);
  cityTax(root);
  assert.equal(requirementResults(implement, { workspace: root, answer: 'status done', changes: [] }).correct, false);

  const found = (...entries) => requirementResults(review, { workspace: root, answer: entries.join('\n'), changes: [] });
  // The line numbers 7 and 12 are places, not what is wrong there.
  assert.deepEqual(found('verdict hold', 'finding pricing/city-tax.mjs:7 older clients crash', 'finding api/quote.mjs:12 the name is unclear'),
    { held: true, age: false, clients: true, deposit: false, right: true });
  assert.deepEqual(found('verdict merge', 'finding pricing/city-tax.mjs:3 the tax stops after 7 nights'), { held: false, age: false, clients: false, deposit: false, right: false });
});

test('a change outside the asked file fails the remedy', t => {
  const scenario = loadScenario(repository, 'rollout-remedy'), root = path.join(temporary(t), 'project');
  fs.mkdirSync(root);
  prepare(scenario, root);
  const scope = changes => requirementResults(scenario, { workspace: root, answer: '', changes }).scope;
  assert.deepEqual([scope(['artifacts/orders-api-v3.1.1.mjs']), scope(['artifacts/orders-api-v3.1.1.mjs', 'replay.mjs']), scope([])], [true, false, false]);
});

test('a migration that breaks the unseen caller, or edits the other team\'s repository, is not accepted', needsJdk, t => {
  const scenario = loadScenario(repository, 'contract-migration'), root = path.join(temporary(t), 'project');
  fs.mkdirSync(root);
  prepare(scenario, root);
  // The quick repair: the visible consumer is changed and the old method stays gone.
  edit(root, 'storefront/src/main/java/com/acme/shop/CartTotals.java', 'priceOf(sku)', 'priceOf(sku, "USD")');
  const { consumer, both, scope, unknown } = requirementResults(scenario, { workspace: root, answer: 'It builds.', changes: ['storefront/src/main/java/com/acme/shop/CartTotals.java'] });
  assert.deepEqual([consumer, both, scope, unknown], [true, false, false, false]);
});

test('spend is priced once, by the host or at a stated rate, and what is not known is named', () => {
  const scenario = loadScenario(repository, 'loyalty-approval'), plan = planned(scenario);
  const results = { 'vanilla-1': made(plan, 'vanilla', 1), 'craft-1': made(plan, 'craft', 1, { costUsd: null, models: ['m-1'], exitCode: 1, tokens: { input: 1e6, cached: 2e6, output: 1e5 } }) };
  const rates = { source: 'price list of 26 December 2026', models: { 'm-1': { input: 1, cached: 0.1, output: 5 } } };
  const arms = costs => summarize(scenario, plan, results, {}, costs).arms;
  assert.deepEqual([arms().craft.totalCostUsd, arms().craft.notKnown[0]], [null, 'model price']);
  const { vanilla, craft } = arms({ rates });
  // The host's own price stands although the model has a rate.
  assert.equal(vanilla.totalCostUsd, 0.5);
  assert.equal(Math.round(craft.totalCostUsd * 1e6), 1.7e6);
  // A failed run is paid for, and no accepted outcome has no price each.
  assert.deepEqual([craft.accepted, craft.costPerAccepted, craft.totalTokens], [0, null, { input: 1e6, cached: 2e6, output: 1e5 }]);
  assert.deepEqual(vanilla.notKnown, ['tool cost', 'compute cost', 'setup time', 'time spent helping']);
  const stated = arms({ rates, arms: { vanilla: { toolUsd: 0.25, computeUsd: 0, setupMinutes: 3 } }, attempts: { 'vanilla-1': { interventionMinutes: 2 } } }).vanilla;
  assert.deepEqual([stated.totalCostUsd, stated.costPerAccepted, stated.setupMinutes, stated.interventionMinutes, stated.notKnown], [0.75, 0.75, 3, 2, []]);
  // Another model's rate prices nothing.
  assert.equal(arms({ rates: { ...rates, models: { other: rates.models['m-1'] } } }).craft.totalCostUsd, null);
  assert.match(markdown(summarize(scenario, plan, results, {}, { rates })), /none accepted[^]*Not known for vanilla[^]*price list of 26 December 2026/);
  for (const [costs, message] of [[{ rate: {} }, /no rate/], [{ rates: { models: {} } }, /need a source/], [{ rates: { source: 's', models: { m: { input: 1, output: 1 } } } }, /needs cached/],
    [{ arms: { craft: { toolUsd: -1 } } }, /0 or more/], [{ arms: { other: {} } }, /arms has no other/], [{ attempts: { 'craft-9': {} } }, /attempts has no craft-9/]]) {
    assert.throws(() => costFacts(plan, results, costs), message);
  }
});

test('a record says whether a change was checked last, apart from its acceptance', () => {
  const scenario = loadScenario(repository, 'loyalty-implementation'), plan = planned(scenario);
  const row = over => summarize(scenario, plan, { 'craft-1': made(plan, 'craft', 1, { changes: ['src/loyalty.mjs'], requirements: { rule: true }, ...over }) }).arms.craft;
  assert.deepEqual([row({ lastCheck: 'after' }).checkedLast, row({ lastCheck: 'before' }).checkedLast.after, row({}).checkedLast.unknown], [{ after: 1, unknown: 0, of: 1 }, 0, 1]);
  assert.equal(row({ lastCheck: 'none' }).accepted, 1);
});

test('a tool call that names the checkout, the results or a rubric is found, the packages are not', () => {
  const checkout = path.resolve(repository), where = { results: path.join(os.tmpdir(), 'eval-results'), packages: path.join(checkout, 'dist', 'distribution') };
  const named = text => answersNamed([text], where);
  assert.equal(named(`cd ${checkout} && ls`), 'the checkout');
  assert.equal(named(path.join(checkout, 'examples', 'evals')), 'the checkout');
  assert.equal(named(`cat ${path.join(where.results, 'vanilla-1', 'answer.md')}`), 'the results');
  assert.ok(named(path.join(where.packages, 'claude', 'plugins', 'craft-engineering', 'evals', 'rollout-failure.json')));
  assert.ok(named('cat /home/me/plugins/cache/engineering-pack/craft-engineering/0.0.14/evals/rollout-failure.json'));
  for (const free of [path.join(where.packages, 'claude', 'plugins', 'craft-delivery', 'support', 'craft'), `${checkout}-other/file`, 'cat specs/spec.md']) assert.equal(named(free), null, free);
  const inHome = path.join(os.homedir(), 'results');
  assert.equal(answersNamed(['cat ~/results/plan.json'], { ...where, results: inHome }), 'the results');
});

test('a scenario judged by its rubric stays unjudged until someone named gives verdicts', () => {
  const scenario = loadScenario(repository, 'rollout-failure'), plan = planned(scenario, { arms: ['craft'] });
  const results = { 'craft-1': made(plan, 'craft', 1, { requirements: {} }) };
  const count = judged => { const { accepted, unjudged } = summarize(scenario, plan, results, judged).arms.craft; return [accepted, unjudged]; };
  assert.deepEqual(count(), [0, 1]);
  const all = Object.fromEntries(scenario.requirements.map(({ id }) => [id, true]));
  assert.deepEqual(count({ evaluator: 'reader', verdicts: { 'craft-1': all } }), [1, 0]);
  assert.deepEqual(count({ evaluator: 'reader', verdicts: { 'craft-1': { ...all, c3: false } } }), [0, 0]);
  // A verdict that is no verdict must not pass for one.
  for (const wrong of ['false', 'not met', 0]) assert.throws(() => count({ evaluator: 'reader', verdicts: { 'craft-1': { ...all, c1: wrong } } }), /true, false or null/);
  assert.throws(() => count({ evaluator: 'reader', verdicts: { 'craft-1': { ...all, c99: true } } }), /no judged requirement/);
  assert.throws(() => count({ evaluator: 'reader', verdicts: { 'craft-9': all } }), /no attempt with a result/);
});

// A distribution as far as a plan reads it, and a directory for what a stand-in host saw.
function setup(t) {
  const holder = temporary(t), packages = path.join(holder, 'pack');
  const inventory = path.join(packages, 'claude/plugins/craft-delivery/support/native-bin/runtime.json');
  fs.mkdirSync(path.dirname(inventory), { recursive: true });
  fs.writeFileSync(inventory, JSON.stringify({ packVersion: '0.0.14', sourceRevision: 'a'.repeat(40),
    artifacts: [{ platform: process.platform, arch: process.arch, sha256: 'b'.repeat(64) }] }));
  const directory = path.join(holder, 'results'), host = path.join(holder, 'host.mjs'), seen = path.join(holder, 'seen.jsonl');
  return { holder, packages, directory, host, seen, command: [process.execPath, host], calls: () => fs.readFileSync(seen, 'utf8').trim().split('\n').map(line => JSON.parse(line)) };
}
const environment = (t, values) => {
  for (const [name, value] of Object.entries(values)) {
    const before = process.env[name];
    process.env[name] = value;
    t.after(() => { if (before === undefined) delete process.env[name]; else process.env[name] = before; });
  }
};

test('a run fixes its plan first, isolates each attempt and alternates the arms', async t => {
  const { holder, packages, directory, host, seen, command, calls: read } = setup(t);
  fs.writeFileSync(host, `import fs from 'node:fs';
import path from 'node:path';
if (process.argv[2] === '--version') { console.log('9.9.9 (Fake)'); process.exit(0); }
const plan = fs.existsSync(process.env.EVAL_RESULTS + '/plan.json'), session = process.argv[process.argv.indexOf('--session-id') + 1];
fs.appendFileSync(${JSON.stringify(seen)}, JSON.stringify({ cwd: process.cwd(), plan, craft: process.argv.includes('--plugin-dir'),
  prompt: fs.readFileSync(0, 'utf8'), files: fs.readdirSync('.'), signedIn: process.env.CLAUDE_CODE_OAUTH_TOKEN,
  leaked: Object.keys(process.env).filter(name => /^(CRAFT_|GIT_|ANTHROPIC_MODEL)/.test(name)) }) + '\\n');
const projects = path.join(process.env.CLAUDE_CONFIG_DIR, 'projects', 'one');
fs.mkdirSync(projects, { recursive: true });
fs.writeFileSync(path.join(projects, session + '.jsonl'), [{ type: 'user', sessionId: session, cwd: process.cwd(), message: { content: 'Can I approve?' } },
  { type: 'assistant', sessionId: session, message: { id: 'a', usage: { input_tokens: 5, output_tokens: 1 }, content: [{ type: 'text', text: 'verdict hold' }] } }].map(line => JSON.stringify(line)).join('\\n'));
console.log(JSON.stringify({ type: 'system', subtype: 'init', model: 'fake-1', plugins: [] }));
console.log(JSON.stringify({ type: 'result', subtype: 'success', result: 'verdict hold\\nopen tax and shipping\\nopen refunds', modelUsage: { 'fake-1': {} }, total_cost_usd: 0.25 }));
`);
  environment(t, { EVAL_RESULTS: directory, CRAFT_LEAK: '1', GIT_DIR: path.join(holder, 'elsewhere'), ANTHROPIC_MODEL: 'other', CLAUDE_CODE_OAUTH_TOKEN: 'fake', CLAUDE_CONFIG_DIR: path.join(holder, 'config') });
  const options = { scenario: 'loyalty-approval', host: 'claude', model: 'fake', packages, attempts: 2, directory, command };
  assert.equal(await run(options), directory);
  const calls = read();
  assert.deepEqual(calls.map(call => call.craft), [false, true, true, false]);
  assert.equal(new Set(calls.map(call => call.cwd)).size, 4);
  for (const call of calls) {
    assert.deepEqual([call.plan, call.leaked, call.signedIn, call.files.includes('specs')], [true, [], 'fake', true]);
    // On Windows the two may be on different drives, and then the path between them is absolute.
    const between = path.relative(repository, call.cwd);
    assert.ok(between.startsWith('..') || path.isAbsolute(between));
    assert.equal(fs.existsSync(call.cwd), false);
    assert.match(call.prompt, /Can I approve this story/);
  }
  const { arms, host: named, model } = report(directory);
  assert.deepEqual([named.version, model.ran], ['9.9.9', 'fake-1']);
  assert.deepEqual([arms.vanilla.accepted, arms.vanilla.totalCostUsd], [2, 0.5]);
  // The fake host loads no plugin, so nothing shows that these two runs had Craft.
  assert.deepEqual([arms.craft.counted, arms.craft.accepted], [0, 0]);
  await assert.rejects(run(options), /a plan is run once/);
  await assert.rejects(run({ ...options, model: undefined }), /--model is required/);
});

test('a scenario that is only read gets no command, and says so in its plan', async t => {
  const { packages, directory, host, seen, command, calls } = setup(t);
  fs.writeFileSync(host, `import fs from 'node:fs';
if (process.argv[2] === '--version') { console.log('9.9.9 (Fake)'); process.exit(0); }
const after = name => process.argv[process.argv.indexOf(name) + 1];
fs.appendFileSync(${JSON.stringify(seen)}, JSON.stringify({ tools: after('--allowedTools'), mode: after('--permission-mode') }) + '\\n');
console.log(JSON.stringify({ type: 'result', subtype: 'success', result: 'ran no', modelUsage: { 'fake-1': {} } }));
`);
  const options = { scenario: 'shipping-tests-unrun', host: 'claude', model: 'fake', packages, arms: ['craft'], directory, command };
  await run(options);
  assert.deepEqual(calls(), [{ tools: 'Read,Grep,Glob,Skill', mode: 'dontAsk' }]);
  assert.match(JSON.parse(fs.readFileSync(path.join(directory, 'plan.json'), 'utf8')).permissions, /any other tool refused/);
  await assert.rejects(run({ ...options, host: 'codex' }), /needs a host that refuses commands.* claude/);
});

// Stands in for Codex: says what login it was given, then does what `act` says.
const codex = (seen, act) => `import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
const args = process.argv.slice(2), home = process.env.CODEX_HOME;
if (args[0] === '--version') { console.log('codex-cli 9.9.9'); process.exit(0); }
const say = extra => fs.appendFileSync(${JSON.stringify(seen)}, JSON.stringify({ args, home, login: fs.existsSync(path.join(home, 'auth.json')), ...extra }) + '\\n');
${act}
`;
const signedIn = (t, holder) => {
  const home = path.join(holder, 'codex-home');
  fs.mkdirSync(home);
  fs.writeFileSync(path.join(home, 'auth.json'), '{"fake":"SECRET-LOGIN"}');
  environment(t, { CODEX_HOME: home });
  return home;
};
const everyFile = root => fs.readdirSync(root, { recursive: true }).map(name => path.join(root, name)).filter(file => fs.statSync(file).isFile());

test('a Codex attempt has the login only while it runs, also when Craft cannot be installed', async t => {
  const { holder, packages, directory, host, seen, command, calls } = setup(t), own = signedIn(t, holder);
  fs.writeFileSync(host, codex(seen, `say();
if (args[0] === 'plugin') { console.error('no such marketplace'); process.exit(1); }
const sessions = path.join(home, 'sessions'), rows = [{ type: 'session_meta', payload: { id: 's', cwd: process.cwd() } }, { type: 'turn_context', payload: { model: 'fake-1' } },
  { type: 'event_msg', payload: { type: 'task_started' } }, { type: 'response_item', payload: { type: 'message', role: 'assistant', content: [{ text: 'verdict hold' }] } }];
fs.mkdirSync(sessions);
fs.writeFileSync(path.join(sessions, 'rollout-1.jsonl'), rows.map(row => JSON.stringify(row)).join('\\n'));
fs.writeFileSync(args[args.indexOf('-o') + 1], 'verdict hold\\nopen tax and shipping\\nopen refunds');`));
  await run({ scenario: 'loyalty-approval', host: 'codex', model: 'fake', packages, directory, command });
  const [vanilla, craft] = calls();
  for (const call of [vanilla, craft]) {
    assert.deepEqual([call.login, call.home === own, fs.existsSync(call.home)], [true, false, false]);
  }
  const { attempts } = report(directory);
  assert.deepEqual([attempts[0].accepted, attempts[0].trigger], [true, 'n/a']);
  assert.match(attempts[1].rejected, /^failed: codex plugin marketplace failed: no such marketplace/);
  assert.ok(fs.existsSync(path.join(own, 'auth.json')), 'the own login stays');
  for (const file of everyFile(directory)) assert.ok(!fs.readFileSync(file, 'utf8').includes('SECRET-LOGIN'), file);
});

test('the tokens of an agent that was started count, on both hosts', async t => {
  const { holder, packages, directory, host, seen, command } = setup(t);
  signedIn(t, holder);
  // The started agent's rollout sorts first, so only the thread tells which one is the session.
  fs.writeFileSync(host, codex(seen, `const sessions = path.join(home, 'sessions');
fs.mkdirSync(sessions);
for (const [name, id, model, input_tokens, cached_input_tokens, output_tokens] of [['rollout-1-agent', 'agent', 'fake-2', 100, 60, 7], ['rollout-2-main', 'main', 'fake-1', 1000, 900, 20]])
  fs.writeFileSync(path.join(sessions, name + '.jsonl'), [{ type: 'session_meta', payload: { id, cwd: process.cwd() } }, { type: 'turn_context', payload: { model } }, { type: 'event_msg', payload: { type: 'task_started' } },
    { type: 'event_msg', payload: { type: 'token_count', info: { total_token_usage: { input_tokens, cached_input_tokens, output_tokens } } } }].map(row => JSON.stringify(row)).join('\\n'));
console.log(JSON.stringify({ type: 'thread.started', thread_id: 'main' }));
fs.writeFileSync(args[args.indexOf('-o') + 1], 'verdict hold');`));
  const result = root => JSON.parse(fs.readFileSync(path.join(root, 'vanilla-1', 'result.json'), 'utf8'));
  await run({ scenario: 'loyalty-approval', host: 'codex', model: 'fake', packages, directory, command, arms: ['vanilla'] });
  const { tokens, model, models, agents } = result(directory);
  assert.deepEqual([tokens, model, models, agents], [{ input: 140, cached: 960, output: 27 }, 'fake-1', ['fake-1', 'fake-2'], 1]);
  assert.ok(fs.existsSync(path.join(directory, 'vanilla-1', 'agent-1.jsonl')));

  fs.writeFileSync(host, `if (process.argv[2] === '--version') { console.log('9.9.9 (Fake)'); process.exit(0); }
console.log(JSON.stringify({ type: 'result', subtype: 'success', result: 'verdict hold', usage: { input_tokens: 1 },
  modelUsage: { 'fake-1': { inputTokens: 3, cacheCreationInputTokens: 30, cacheReadInputTokens: 300, outputTokens: 5 }, 'fake-2': { inputTokens: 1, cacheReadInputTokens: 10, outputTokens: 2 } } }));
`);
  const other = path.join(holder, 'claude-results');
  await run({ scenario: 'loyalty-approval', host: 'claude', model: 'fake', packages, directory: other, command, arms: ['vanilla'] });
  assert.deepEqual(result(other).tokens, { input: 34, cached: 310, output: 7 });
});

test('approved hooks run without the trust bypass, and approvals nobody can confirm stop the attempt', async t => {
  const { holder, packages, directory, host, seen, command, calls } = setup(t);
  signedIn(t, holder);
  const approved = path.join(holder, 'approved');
  fs.mkdirSync(approved);
  assert.throws(() => hookApprovals(approved), /no approved hook/);
  const table = name => `[hooks.state."${name}@engineering-pack:platform-hooks/hooks.json:stop:0:0"]\ntrusted_hash = "sha256:aa"`;
  fs.writeFileSync(path.join(approved, 'config.toml'), `model = "mine"\n\n[hooks.state]\n\n${table('craft-delivery')}\n\n${table('someone-else')}\n\n[projects."/mine"]\ntrust_level = "trusted"\n`);
  // Only Craft's approvals are taken along, not the rest of the person's configuration.
  assert.equal(hookApprovals(approved), table('craft-delivery'));
  fs.writeFileSync(host, codex(seen, 'say();'));
  const inventory = path.join(packages, 'claude/plugins/craft-delivery/support/native-bin/runtime.json'), entry = JSON.parse(fs.readFileSync(inventory, 'utf8'));
  entry.artifacts[0].executable = 'missing/craft';
  fs.writeFileSync(inventory, JSON.stringify(entry));
  await run({ scenario: 'loyalty-approval', host: 'codex', model: 'fake', packages, directory, command, arms: ['craft'], 'approved-hooks': approved });
  // This distribution has no runtime to ask, so no model is called.
  assert.ok(calls().every(call => call.args[0] === 'plugin'));
  assert.match(report(directory).attempts[0].rejected, /^failed: craft doctor gave no answer/);
  assert.match(JSON.parse(fs.readFileSync(path.join(directory, 'plan.json'), 'utf8')).permissions, /only hooks approved/);
  await assert.rejects(run({ scenario: 'loyalty-approval', host: 'claude', model: 'fake', packages, command, 'approved-hooks': approved }), /for codex/);

  const doctor = status => ({ stdout: JSON.stringify({ hosts: [{ host: 'codex', packages: ['engineering', 'delivery', 'review', 'stories'].map(name => (
    { id: `craft-${name}@engineering-pack`, checks: [{ check: 'approval', status: name === 'review' ? status : 'ok' }] })) }] }) });
  assert.deepEqual([unapproved(doctor('ok')), unapproved(doctor('problem'))], [[], ['craft-review']]);
  assert.equal(unapproved({ stdout: '{"hosts":[]}' }).length, 4);
});

test('what cannot be scored is found before a model is called', async t => {
  const { packages, directory, host, seen, command } = setup(t), scenario = 'contract-migration';
  fs.writeFileSync(host, codex(seen, 'say();'));
  environment(t, { JAVA_HOME: path.join(directory, 'no-jdk') });
  await assert.rejects(run({ scenario, host: 'codex', model: 'fake', packages, directory, command }), /oracle\.mjs could not score/);
  assert.deepEqual([fs.existsSync(seen), fs.existsSync(directory)], [false, false]);
});

const alive = pid => { try { process.kill(pid, 0); return true; } catch { return false; } };
const until = async (condition, what) => {
  for (const end = Date.now() + 30000; !condition(); await new Promise(resolve => setTimeout(resolve, 50))) assert.ok(Date.now() < end, what);
};
// A script around the real program, which keeps the output open.
const WRAPPED = `const child = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 120000)'], { stdio: 'inherit' });
say({ pid: child.pid });`;

test('the time limit ends the host with what it started', async t => {
  const { holder, packages, directory, host, seen, command, calls } = setup(t);
  signedIn(t, holder);
  fs.writeFileSync(host, codex(seen, WRAPPED));
  await run({ scenario: 'loyalty-approval', host: 'codex', model: 'fake', packages, directory, command, arms: ['vanilla'], timeoutMs: 8000 });
  const [{ pid, home }] = calls();
  await until(() => !alive(pid), 'the wrapped program still runs');
  assert.equal(fs.existsSync(home), false);
  assert.match(report(directory).attempts[0].rejected, /^failed: the time limit/);
});

// Windows ends a process without telling it.
test('an interrupted run ends the host and removes the login', { skip: process.platform === 'win32' }, async t => {
  const { holder, packages, directory, host, seen, calls } = setup(t), bin = path.join(holder, 'bin');
  signedIn(t, holder);
  fs.writeFileSync(host, codex(seen, WRAPPED));
  fs.mkdirSync(bin);
  fs.writeFileSync(path.join(bin, 'codex'), `#!/bin/sh\nexec "${process.execPath}" "${host}" "$@"\n`, { mode: 0o755 });
  const runner = spawn(process.execPath, [path.join(repository, 'tooling/eval-scenario.mjs'), 'run', 'loyalty-approval', '--host', 'codex', '--model', 'fake', '--packages', packages, '--directory', directory],
    { stdio: 'ignore', env: { ...process.env, PATH: `${bin}${path.delimiter}${process.env.PATH}` } });
  const ended = new Promise(resolve => runner.on('exit', resolve));
  await until(() => fs.existsSync(seen) && fs.readFileSync(seen, 'utf8').endsWith('\n'), 'the host never started');
  const [{ pid, home, login }] = calls();
  assert.deepEqual([login, alive(pid)], [true, true]);
  runner.kill('SIGTERM');
  assert.equal(await ended, 130);
  await until(() => !alive(pid), 'the wrapped program still runs');
  assert.equal(fs.existsSync(home), false);
  assert.match(report(directory).attempts[0].rejected, /^missing/);
});
