import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { ADAPTERS } from '../tooling/build.mjs';
import { installSizes, installSizeTable } from '../tooling/install-size.mjs';

const MiB = 2 ** 20;
function exported(t) {
  const dist = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-install-size-'));
  t.after(() => fs.rmSync(dist, { recursive: true, force: true }));
  const put = (name, bytes) => {
    fs.mkdirSync(path.dirname(path.join(dist, name)), { recursive: true });
    fs.writeFileSync(path.join(dist, name), Buffer.alloc(bytes));
  };
  for (const host of Object.keys(ADAPTERS)) put(`${host}/AGENTS.md`, MiB);
  put('distribution/README.md', MiB);
  put('distribution/.claude-plugin/marketplace.json', MiB);
  put('distribution/docs/INSTALL.md', 5 * MiB);
  put('distribution/codex/packages/craft-delivery/AGENTS.md', 7 * MiB);
  for (const target of ['one', 'two']) {
    put(`distribution/claude/plugins/craft-delivery/support/native-bin/${target}/native-bin/craft`, 3 * MiB);
    put(`distribution/claude/plugins/craft-artifacts/support/artifacts-bin/${target}/native-bin/craft-artifacts.exe`, MiB);
  }
  // The launcher has the executable's name but is not one.
  put('distribution/claude/plugins/craft-delivery/support/craft', 0);
  return dist;
}

test('installed size counts what each host checks out and copies', t => {
  const sizes = installSizes(exported(t));
  assert.deepEqual(sizes.map(size => size.host).sort(), Object.keys(ADAPTERS).sort());
  const of = host => sizes.find(size => size.host === host);
  // Root files, the marketplace and the plugins; not the docs or another host's folder.
  assert.deepEqual(of('claude'), { host: 'claude', sparse: true, checkoutBytes: 10 * MiB, cacheBytes: 8 * MiB,
    optionalBytes: 4 * MiB, executables: 8, runnable: 4 });
  assert.equal(of('codex').checkoutBytes, 8 * MiB);
  // Gemini CLI installs the whole distribution; an export without executables counts none.
  assert.equal(of('gemini-extension').checkoutBytes, 22 * MiB);
  assert.deepEqual([of('agents').checkoutBytes, of('agents').executables, of('agents').runnable], [MiB, 0, 0]);
  const table = installSizeTable(sizes);
  assert.match(table, /^\| claude \(sparse\) \| 10\.0 MiB \| 8\.0 MiB \| 4\.0 MiB \| 8 \| 4 \|$/m);
  assert.match(table, /^\| gemini-extension \| 22\.0 MiB \| unknown \|/m);
  assert.match(table, /^\| opencode \(sparse\) \| 1\.0 MiB \| none \|/m);
});

test('an export that was not built is refused, not reported as empty', t => {
  const dist = exported(t);
  fs.rmSync(path.join(dist, 'cursor'), { recursive: true });
  assert.throws(() => installSizes(dist), /export not built: cursor/);
});
