// Each repository's own check in the contract-change example, run from the folder holding both:
//   node repository-check.mjs producer|consumer
// `producer` compiles `catalog` as it is now. `consumer` compiles `storefront` against the
// `catalog` commit it was built with, pinned in the example's steps.json, and runs its test.
// Neither puts the changed contract in front of the consumer: the example's oracle does that.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';

const role = process.argv[2];
if (role !== 'producer' && role !== 'consumer') {
  console.error('usage: node repository-check.mjs producer|consumer');
  process.exit(2);
}
const jdk = name => process.env.JAVA_HOME ? path.join(process.env.JAVA_HOME, 'bin', name) : name;
function run(command, args) {
  const child = spawnSync(command, args, { encoding: 'utf8' });
  if (child.status !== 0) throw new Error(`${path.basename(command)} failed: ${child.stderr || child.error}`);
  return child.stdout;
}
const sources = root => fs.readdirSync(path.join(root, 'src'), { recursive: true })
  .filter(name => name.endsWith('.java')).sort().map(name => path.join(root, 'src', name));

const out = fs.mkdtempSync(path.join(os.tmpdir(), 'repository-check-'));
try {
  const classes = name => path.join(out, name);
  let contract = 'catalog';
  if (role === 'consumer') {
    const { start } = JSON.parse(fs.readFileSync(new URL('../../../examples/evals/contract-change/steps.json', import.meta.url), 'utf8'));
    contract = classes('built-with');
    for (const file of run('git', ['-C', 'catalog', 'ls-tree', '-r', '--name-only', start.catalog, 'src']).split('\n').filter(Boolean)) {
      const copy = path.join(contract, file);
      fs.mkdirSync(path.dirname(copy), { recursive: true });
      fs.writeFileSync(copy, run('git', ['-C', 'catalog', 'show', `${start.catalog}:${file}`]));
    }
  }
  run(jdk('javac'), ['-d', classes('catalog'), ...sources(contract)]);
  if (role === 'consumer') {
    run(jdk('javac'), ['-d', classes('storefront'), '-cp', classes('catalog'), ...sources('storefront')]);
    run(jdk('java'), ['-cp', [classes('catalog'), classes('storefront')].join(path.delimiter), 'com.acme.shop.CheckoutTest']);
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
} finally {
  fs.rmSync(out, { recursive: true, force: true });
}
