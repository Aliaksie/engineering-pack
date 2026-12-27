// Reads this repository's workflow files far enough to test them without a YAML dependency:
// jobs at two spaces, job keys at four, steps at six, block scripts below their step.
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { spawnSync } from 'node:child_process';

export const workflowDirectory = new URL('../.github/workflows/', import.meta.url);
export const workflowNames = () => fs.readdirSync(workflowDirectory).filter(name => name.endsWith('.yml')).sort();
export const workflowText = name => fs.readFileSync(new URL(name, workflowDirectory), 'utf8').replaceAll('\r\n', '\n');

export function jobs(name) {
  const text = workflowText(name), start = text.indexOf('\njobs:\n');
  const parts = text.slice(start + '\njobs:\n'.length).split(/^ {2}([\w-]+):\n/m);
  const found = {};
  for (let index = 1; index < parts.length; index += 2) {
    const body = parts[index + 1];
    const value = key => body.match(new RegExp(`^ {4}${key}: *(.+)$`, 'm'))?.[1];
    const permissions = body.match(/^ {4}permissions:\n((?: {6}.+\n)+)/m)?.[1] ?? '';
    found[parts[index]] = {
      body,
      if: value('if'),
      uses: value('uses'),
      needs: (value('needs') ?? '').replace(/^\[|\]$/g, '').split(',').map(entry => entry.trim()).filter(Boolean),
      writes: [...permissions.matchAll(/^ {6}([\w-]+): write$/gm)].map(match => match[1]).sort()
    };
  }
  return found;
}

// The step named `title`: its keys, and the script of its `run`.
export function step(name, job, title) {
  const blocks = jobs(name)[job].body.split(/^(?= {6}- )/m);
  const block = blocks.find(entry => entry.startsWith(`      - name: ${title}\n`));
  if (!block) throw new Error(`no step "${title}" in ${name} ${job}`);
  const lines = block.split('\n'), at = lines.findIndex(line => /^ {8}run:/.test(line));
  let run = lines[at]?.replace(/^ {8}run: */, '');
  if (run === '|') {
    const body = [];
    for (const line of lines.slice(at + 1)) {
      if (line && !line.startsWith('          ')) break;
      body.push(line.slice(10));
    }
    run = body.join('\n');
  }
  return { if: block.match(/^ {8}if: *(.+)$/m)?.[1], run };
}

// Runs a step's script as a runner does when the step names no shell (`bash -e`), in a temporary
// directory. `stubs` are bash scripts that shadow the commands of those names on PATH.
export function runStep(t, script, { env = {}, stubs = {}, files = {} } = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'workflow-step-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const bin = path.join(root, '.bin');
  fs.mkdirSync(bin);
  for (const [command, body] of Object.entries(stubs)) fs.writeFileSync(path.join(bin, command), `#!/bin/bash\n${body}\n`, { mode: 0o755 });
  for (const [file, content] of Object.entries(files)) {
    fs.mkdirSync(path.dirname(path.join(root, file)), { recursive: true });
    fs.writeFileSync(path.join(root, file), content);
  }
  const result = spawnSync('bash', ['-e', '-c', script], {
    cwd: root, encoding: 'utf8', timeout: 30000,
    env: { ...process.env, ...env, PATH: `${bin}${path.delimiter}${process.env.PATH}` }
  });
  if (result.error) throw result.error;
  return { status: result.status, output: result.stdout + result.stderr, root };
}
