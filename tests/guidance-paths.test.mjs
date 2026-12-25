import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { nativeCommand } from './craft.mjs';

// Each host export installs package skills in its own layout. A routing hint names the guidance
// it reads by the file that layout holds, so every reference and step a route selects must
// resolve to a file in every built export.
const repository = fileURLToPath(new URL('../', import.meta.url));
const dist = path.join(repository, 'dist');
const catalog = JSON.parse(fs.readFileSync(path.join(repository, 'engine/routing/catalog.json'), 'utf8'));
const exports = ['claude', 'codex', 'copilot', 'cursor', 'gemini', 'gemini-extension', 'antigravity', 'opencode', 'jetbrains', 'agents'];

const risks = [...new Set(catalog.entries.flatMap(entry => entry.when.risks ?? []))];
const files = ['a.js', 'a.ts', 'a.py', 'a.go', 'a.cs', 'A.java', '.github/workflows/ci.yml', 'web/App.tsx'];
const routes = [
  ['--intent', 'investigate', ...risks.flatMap(risk => ['--risk', risk]), ...files.flatMap(file => ['--file', file])],
  ['--intent', 'plan'],
  ['--intent', 'verify', ...risks.flatMap(risk => ['--risk', risk])],
];
// Provider guidance needs a project that declares the provider; every other reference is reached.
const reachable = new Set(catalog.entries.filter(entry => !entry.when.providers).flatMap(entry => entry.references ?? []));

for (const host of exports) {
  test(`every routed reference resolves to a file in the ${host} export`, (t) => {
    const bundle = path.join(dist, host);
    assert.ok(fs.existsSync(bundle), `build the exports first: ${bundle}`);
    const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-paths-')));
    t.after(() => fs.rmSync(root, { recursive: true, force: true }));
    const seen = new Set();
    for (const args of routes) {
      const outcome = nativeCommand(['route', '--root', root, ...args, '--bundle', bundle], { structured: true });
      assert.equal(outcome.exitCode, 0, outcome.stderr);
      const plan = JSON.parse(outcome.stdout);
      for (const reference of plan.references ?? []) {
        seen.add(reference);
        const file = plan.paths?.[reference];
        assert.ok(file && fs.statSync(file).isFile(), `${host}: ${reference} has no installed file`);
      }
      for (const step of plan.steps ?? []) {
        // A workflow's own step comes from its skill and names no file.
        if (!step.reference) continue;
        seen.add(step.reference);
        assert.ok(step.path && fs.statSync(step.path).isFile(), `${host}: step ${step.id} has no installed file`);
      }
    }
    assert.deepEqual([...reachable].filter(reference => !seen.has(reference)), []);
  });
}
