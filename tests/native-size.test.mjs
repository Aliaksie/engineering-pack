import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { staticLibraries } from '../tooling/native-bundle.mjs';

const executed = (packageId, libs, directory) => JSON.stringify({ reason: 'build-script-executed', package_id: packageId,
  linked_libs: libs, linked_paths: directory ? [`native=${directory}`] : [], cfgs: [], env: [], out_dir: directory ?? '' });

test('static libraries are read from build-script messages, per package, on Unix and Windows names', t => {
  const base = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-native-size-'));
  t.after(() => fs.rmSync(base, { recursive: true, force: true }));
  const unix = path.join(base, 'go'), windows = path.join(base, 'php');
  fs.mkdirSync(unix); fs.mkdirSync(windows);
  fs.writeFileSync(path.join(unix, 'libtree-sitter-go.a'), 'x'.repeat(5));
  fs.writeFileSync(path.join(windows, 'tree-sitter-php.lib'), 'x'.repeat(3));
  fs.writeFileSync(path.join(windows, 'tree-sitter-php-only.lib'), 'x'.repeat(2));
  const messages = [
    'Compiling noise',
    JSON.stringify({ reason: 'compiler-artifact', package_id: 'path+file:///x#craft-application@0.0.10' }),
    executed('registry+https://github.com/rust-lang/crates.io-index#tree-sitter-php@0.25.2', ['static=tree-sitter-php', 'static=tree-sitter-php-only'], windows),
    executed('registry+https://github.com/rust-lang/crates.io-index#tree-sitter-go@0.25.0', ['static=tree-sitter-go', 'dylib=c++'], unix),
    executed('registry+https://github.com/rust-lang/crates.io-index#tree-sitter-language@0.1.9', [], null),
    ''
  ].join('\n');
  assert.deepEqual(staticLibraries(messages), [
    { package: 'tree-sitter-go@0.25.0', bytes: 5 },
    { package: 'tree-sitter-php@0.25.2', bytes: 5 }
  ]);
});

test('a static library the build names but did not leave behind fails the bundle', () => {
  const messages = executed('registry+https://github.com/rust-lang/crates.io-index#ring@0.17.14', ['static=ring_core'], os.tmpdir());
  assert.throws(() => staticLibraries(messages), /cannot find the static library ring_core of .*ring@0\.17\.14/);
});
