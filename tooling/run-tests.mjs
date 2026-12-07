import { readdirSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import path from 'node:path';
import { artifactsBinary, nativeBinary } from './lib/native-binary.mjs';

const repository = fileURLToPath(new URL('../', import.meta.url));
const suite = fileURLToPath(new URL('../tests/', import.meta.url));
const selected = readdirSync(suite, { withFileTypes: true })
  .filter(entry => entry.isFile() && entry.name.endsWith('.test.mjs'))
  .map(entry => path.join(suite, entry.name)).sort();
if (!selected.length) throw new Error('The test directory contains no runnable suites');
// Fixtures are removed right after their sessions; no background indexing may outlive them.
const env = { ...process.env, CRAFT_EVIDENCE_WARM: '0' };
try { env.CRAFT_NATIVE_BINARY = nativeBinary(env); env.CRAFT_ARTIFACTS_BINARY = artifactsBinary(env); }
catch (error) { process.stderr.write(`${error.message}\n`); process.exit(1); }
const runner = spawn(process.execPath, ['--test', ...process.argv.slice(2), ...selected], {
  cwd: repository, stdio: 'inherit', shell: false, env
});
runner.once('error', error => { process.stderr.write(`Cannot start test runner: ${error.message}\n`); process.exitCode = 1; });
runner.once('exit', (code, signal) => { process.exitCode = code ?? (signal ? 1 : 0); });
