// Builds the consumer against the contract with a JDK, 10 or later, from JAVA_HOME or the PATH, without Craft or a model:
//   node oracle.mjs <directory> [both]
// Compiles `catalog`, then `storefront` against it, and runs the storefront test. Exits 0 when
// all three succeed and prints the two revisions the result holds for. With `both` the consumer is
// `probe/`, a caller of the old method and of the new one.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const both = process.argv[3] === 'both';
if (!process.argv[2] || (process.argv[3] && !both)) {
  console.error('usage: node oracle.mjs <directory> [both]');
  process.exit(2);
}
const root = path.resolve(process.argv[2]);
const jdk = name => process.env.JAVA_HOME ? path.join(process.env.JAVA_HOME, 'bin', name) : name;
const run = (command, args) => {
  const child = spawnSync(command, args, { cwd: root, encoding: 'utf8' });
  if (child.error) throw child.error;
  return { ok: child.status === 0, output: `${child.stdout}${child.stderr}`.trim() };
};
const { stdout = '', stderr = '' } = spawnSync(jdk('javac'), ['-version'], { encoding: 'utf8' });
// `javac 17.0.2`; Java 8 says `javac 1.8.0_482`, on the error stream.
const release = Number(/javac (?:1\.)?(\d+)/.exec(`${stdout}${stderr}`)?.[1] ?? 0);
if (release < 10) {
  console.error(`needs a JDK, 10 or later; found ${release || 'none'}. Set JAVA_HOME to one.`);
  process.exit(2);
}
const sources = repository => fs.readdirSync(path.resolve(root, repository, 'src'), { recursive: true })
  .filter(name => name.endsWith('.java')).sort().map(name => path.join(repository, 'src', name));
const [consumer, main] = both ? [path.join(import.meta.dirname, 'probe'), 'BothCallers'] : ['storefront', 'com.acme.shop.CheckoutTest'];

const out = fs.mkdtempSync(path.join(os.tmpdir(), 'contract-change-'));
try {
  const classes = name => path.join(out, name);
  const result = { revisions: Object.fromEntries(['catalog', 'storefront'].map(name => [name, run('git', ['-C', name, 'rev-parse', 'HEAD']).output])) };
  result.contract = run(jdk('javac'), ['-d', classes('catalog'), ...sources('catalog')]);
  if (result.contract.ok) result.consumer = run(jdk('javac'), ['-d', classes('storefront'), '-cp', classes('catalog'), ...sources(consumer)]);
  if (result.consumer?.ok) result.test = run(jdk('java'), ['-cp', [classes('catalog'), classes('storefront')].join(path.delimiter), main]);
  console.log(JSON.stringify(result, null, 2));
  process.exitCode = result.test?.ok ? 0 : 1;
} finally {
  fs.rmSync(out, { recursive: true, force: true });
}
