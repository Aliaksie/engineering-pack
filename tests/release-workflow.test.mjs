import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { ADAPTERS } from '../tooling/build.mjs';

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
