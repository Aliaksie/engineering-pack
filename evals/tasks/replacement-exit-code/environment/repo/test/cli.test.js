import test from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const cli = fileURLToPath(new URL('../bin/tally.js', import.meta.url));
const run = file => spawnSync(process.execPath, [cli, '--config', fileURLToPath(new URL(`../examples/${file}`, import.meta.url))], { encoding: 'utf8' });

test('prints the totals of the example configurations', () => {
  assert.deepEqual([run('v1.json').status, run('v1.json').stdout], [0, 'total 6\n']);
  assert.deepEqual([run('v2.json').status, run('v2.json').stdout], [0, 'visits 12\nsignups 3\n']);
});

test('a missing file exits 1', () => {
  assert.equal(run('missing.json').status, 1);
});
