#!/bin/bash
# Reference change: the option, its tests and the changelog line AGENTS.md asks for.
set -euo pipefail
cd /app
node - <<'JS'
const fs = require('fs');
const edit = (file, from, to) => {
  const text = fs.readFileSync(file, 'utf8');
  if (!text.includes(from)) throw new Error(`${file}: expected text not found`);
  fs.writeFileSync(file, text.replace(from, to));
};
edit('src/cli.js',
  "export function run(files, read = file => fs.readFileSync(file, 'utf8')) {\n  const rows = files.map(",
  "export function run(args, read = file => fs.readFileSync(file, 'utf8')) {\n" +
  "  const json = args.includes('--json');\n  const files = args.filter(arg => arg !== '--json');\n  const rows = files.map(");
edit('src/cli.js', "  const total =", "  if (json) return JSON.stringify(rows);\n  const total =");
edit('CHANGELOG.md', '## Unreleased\n', '## Unreleased\n\n- `tally --json` prints one JSON object per file instead of the table.\n');
fs.appendFileSync('test/count.test.js', `
test('--json prints one object per file and no total', () => {
  const files = { a: 'x y', b: 'z' };
  assert.deepEqual(JSON.parse(run(['a', '--json', 'b'], name => files[name])),
    [{ file: 'a', lines: 1, words: 2 }, { file: 'b', lines: 1, words: 1 }]);
});
`);
JS
