import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { compare, expand, score, siteOutcome } from '../tooling/resolution-score.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

// Two methods named `save` on two types, one interface method with one direct implementation,
// and four calls: two to the first `save`, one to the second, one outside the sources.
const labels = expand({
  scope: ['src/'],
  paths: ['src/Store.java', 'src/Use.java', 'src/Other.java', 'src/File.java'],
  methods: [
    { at: [0, 2], type: 'p.Store', signature: 'save(String)', owner: 'interface', abstract: true, direct: [[3, 4]] },
    { at: [2, 2], type: 'p.Other', signature: 'save(String)', owner: 'class', direct: [] },
    { at: [3, 4], type: 'p.File', signature: 'save(String)', owner: 'class', direct: [] },
  ],
  calls: [[1, 5, 11, 'save', 0], [1, 6, 11, 'save', 0], [1, 7, 11, 'save', 1], [1, 8, 9, 'isEmpty', 'java.util.List.isEmpty()']],
});
const declared = (file, line) => ({ declaration: { path: file, line } });

test('labels expand into places, entries and targets', () => {
  assert.equal(labels.methods[0].at, 'src/Store.java:2');
  assert.equal(labels.methods[0].entry, 'p.Store.save(String)');
  assert.deepEqual(labels.methods[0].direct, ['src/File.java:4']);
  assert.equal(labels.calls[0].site, 'src/Use.java:5:11');
  assert.equal(labels.calls[3].external, 'java.util.List.isEmpty()');
  assert.deepEqual(compare(['a', 'b'], ['b', 'c']), { tp: 1, fp: 1, fn: 1 });
});

test('a site lookup is correct only when it resolves to the labeled declaration', () => {
  const [store, other] = labels.methods;
  const call = labels.calls[0];
  assert.equal(siteOutcome(call, store, { entry: { status: 'resolved', method: declared('src/Store.java', 2) } }), 'correct');
  assert.equal(siteOutcome(call, store, { entry: { status: 'resolved', method: declared('src/Other.java', 2) } }), 'wrong');
  assert.equal(siteOutcome(call, store, { entry: { status: 'ambiguous', alternatives: [declared('src/Store.java', 2)] } }), 'ambiguous-listed');
  assert.equal(siteOutcome(call, other, { entry: { status: 'ambiguous', alternatives: [declared('src/Store.java', 2)] } }), 'ambiguous');
  assert.equal(siteOutcome(call, store, { entry: { status: 'unresolved' } }), 'unresolved');
  // A call outside the sources is wrong only when it binds to a source method.
  assert.equal(siteOutcome(labels.calls[3], null, { entry: { status: 'other' } }), 'other');
  assert.equal(siteOutcome(labels.calls[3], null, { entry: { status: 'resolved', method: declared('src/Store.java', 2) } }), 'wrong');
});

test('each tool is scored on the lines that call each method', () => {
  const row = (line, status) => ({ status, call: { path: 'src/Use.java', line } });
  const report = score(labels, {
    sites: {
      'src/Use.java:5:11': { entry: { status: 'resolved', method: declared('src/Store.java', 2), receiver: { via: 'field' } } },
      'src/Use.java:6:11': { entry: { status: 'unresolved', reason: 'the receiver is an expression', receiver: { via: 'expression' } } },
      'src/Use.java:7:11': { entry: { status: 'resolved', method: declared('src/Store.java', 2), receiver: { via: 'parameter' } } },
      'src/Use.java:8:9': { entry: { status: 'other' } },
    },
    methods: {
      0: { status: 'resolved', callers: [row(5, 'resolved'), row(6, 'unresolved')],
        implementations: [{ method: { path: 'src/File.java', line: 4 } }] },
      1: { status: 'resolved', callers: [row(7, 'resolved')], implementations: [] },
    },
    callers: { save: { results: [{ path: 'src/Use.java', line: 5 }, { path: 'src/Use.java', line: 6 }, { path: 'src/Use.java', line: 7 }, { path: 'test/T.java', line: 1 }] } },
    grep: { save: [
      { path: 'src/Store.java', line: 2, text: 'void save(String s);' },
      { path: 'src/Use.java', line: 5, text: 'store.save("a");' },
      { path: 'src/Use.java', line: 6, text: 'make().save("b");' },
      { path: 'src/Use.java', line: 7, text: 'other.save("c");' },
      { path: 'src/Use.java', line: 9, text: '// save the order' },
    ] },
  });
  assert.deepEqual(report.sites.source, { correct: 1, unresolved: 1, wrong: 1 });
  assert.deepEqual(report.sites.external, { other: 1 });
  assert.equal(report.sites.byReason['resolved to another method'], 1);
  // Each method is scored on its own. grep's hits for the name (calls and the declaration) and
  // --callers' rows by name count for both methods called `save`; --implementations names only
  // the resolved calls of each and abstains once.
  assert.deepEqual(report.callers.grep, { tp: 3, fp: 5, fn: 0, precision: 0.375, recall: 1 });
  assert.deepEqual(report.callers.callers, { tp: 3, fp: 3, fn: 0, precision: 0.5, recall: 1 });
  const { abstained, ...implementations } = report.callers.implementations;
  assert.deepEqual(implementations, { tp: 2, fp: 0, fn: 1, precision: 1, recall: 0.667 });
  assert.deepEqual(abstained, { ambiguous: 0, unresolved: 1 });
  assert.deepEqual(report.implementations.direct, { tp: 1, fp: 0, fn: 0, precision: 1, recall: 1 });
  assert.equal(report.implementations.exact, 1);
  assert.deepEqual(report.entries, { resolved: 2 });
});

test('the frozen labels name the pinned repository and cite places inside their scope', () => {
  const frozen = JSON.parse(fs.readFileSync(path.join(root, 'evals/resolution/gson-java.json'), 'utf8'));
  const probes = JSON.parse(fs.readFileSync(path.join(root, 'evals/probes/unfamiliar-repos.json'), 'utf8'));
  assert.ok(probes.repositories[frozen.repository]?.commit);
  const expanded = expand(frozen);
  assert.ok(expanded.calls.length > 1000 && expanded.methods.length > 500);
  for (const call of expanded.calls) {
    assert.ok(frozen.scope.some(prefix => call.path.startsWith(prefix)), call.site);
    assert.ok(call.target === null ? call.external : expanded.methods[call.target], call.site);
  }
});
