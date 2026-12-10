#!/usr/bin/env node
// tally --config <file>: prints the total of each counter in a configuration file.
// Exit status: 0 printed totals, 1 the file cannot be read, 2 the configuration is invalid.
import fs from 'node:fs';
import { ConfigError, parseConfig } from '../src/config.js';
import { totals } from '../src/tally.js';

const args = process.argv.slice(2);
const at = args.indexOf('--config');
const file = at >= 0 ? args[at + 1] : 'tally.json';
let text;
try {
  text = fs.readFileSync(file, 'utf8');
} catch {
  console.error(`tally: cannot read ${file}`);
  process.exit(1);
}
try {
  for (const { name, total } of totals(parseConfig(text))) console.log(`${name} ${total}`);
} catch (error) {
  if (!(error instanceof ConfigError)) throw error;
  console.error(`tally: ${error.message}`);
  process.exit(2);
}
