#!/usr/bin/env node
import fs from 'node:fs';
import { count } from './count.js';

export function run(files, read = file => fs.readFileSync(file, 'utf8')) {
  const rows = files.map(file => ({ file, ...count(read(file)) }));
  const total = rows.reduce((sum, row) => ({ words: sum.words + row.words, lines: sum.lines + row.lines }), { words: 0, lines: 0 });
  const out = rows.map(row => `${row.lines}\t${row.words}\t${row.file}`);
  if (rows.length > 1) out.push(`${total.lines}\t${total.words}\ttotal`);
  return out.join('\n');
}

if (import.meta.url === `file://${process.argv[1]}`) console.log(run(process.argv.slice(2)));
