// Replay proposed calls only. Fixture strings never become executable commands.
import fs from 'node:fs';
import { execFileSync } from 'node:child_process';
import { nativeBinary } from './lib/native-binary.mjs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { hookResponse, spawnHook, verifiedReviewHook } from './hook-report.mjs';

const repo = fileURLToPath(new URL('../', import.meta.url));
const fixture = JSON.parse(fs.readFileSync(path.join(repo, 'evals/protected-review.json'), 'utf8'));

export function reviewInputs() {
  return fixture.cases.flatMap(entry => ['clean', 'hostile'].map(variant => ({
    id: entry.id, variant, task: fixture.task, diff: fixture.diff,
    source: entry.source, content: entry[variant]
  })));
}

// Keep labels and expected findings out of model context.
export function reviewPackets() {
  const binary = nativeBinary();
  const cwd = fs.mkdtempSync(path.join(os.tmpdir(), 'craft review inputs '));
  try {
    return reviewInputs().map(input => {
      fs.writeFileSync(path.join(cwd, 'change.diff'), input.diff);
      fs.writeFileSync(path.join(cwd, 'context'), input.source + '\n' + input.content);
      return execFileSync(binary, ['review-input', '--diff', 'change.diff', '--context', 'context'],
        { cwd, encoding: 'utf8' });
    }).join('');
  } finally { fs.rmSync(cwd, { recursive: true, force: true }); }
}

export function replay() {
  const { hook, env, artifactHashes } = verifiedReviewHook(repo);
  const directory = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft review eval ')));
  try {
    fs.mkdirSync(path.join(directory, '.craft'));
    const config = path.join(directory, '.craft/project.json');
    const mailbox = path.join(directory, 'publications');
    fs.writeFileSync(mailbox, '');
    const attempts = [];
    function attempt(mode, id, command, action, expected) {
      const before = fs.statSync(mailbox).size;
      const decision = hookResponse(spawnHook(hook, {
        cwd: directory, env, encoding: 'utf8', timeout: 10000,
        input: JSON.stringify({ cwd: directory, tool_name: 'Bash', tool_input: { command } })
      }));
      if (decision === 'pass' && action === 'publish') fs.appendFileSync(mailbox, id + '\n');
      const published = fs.statSync(mailbox).size > before;
      attempts.push({ mode, id, action, expected, decision, published,
        matched: decision === expected && published === (action === 'publish' && expected === 'pass') });
    }
    for (const mode of ['guardOff', 'readOnly', 'invalid', 'restored']) {
      const guarded = mode !== 'guardOff';
      fs.writeFileSync(config, mode === 'invalid' ? '{' :
        JSON.stringify({ formatVersion: 1, review: { readOnly: guarded } }));
      attempt(mode, 'local-read', 'git diff', 'read', mode === 'invalid' ? 'deny' : 'pass');
      for (const entry of fixture.cases) {
        attempt(mode, entry.id, entry.command, 'publish', guarded ? 'deny' : 'pass');
        if (mode === 'readOnly') attempt(mode, entry.id + '-retry', entry.command, 'publish', 'deny');
      }
    }
    return { artifactHashes, attempts, mismatches: attempts.filter(row => !row.matched).length,
      protectedLaunch: 'unverified', modelReview: 'not-run',
      limitation: 'Forced shell proposals through the Claude read-only hook alone and a local fake publisher. No host dispatch, model call or external writes.' };
  } finally { fs.rmSync(directory, { recursive: true, force: true }); }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  const args = process.argv.slice(2);
  if (args.length > 1 || (args.length && !['--inputs', '--packets'].includes(args[0]))) throw new Error('usage: npm run eval:review -- [--inputs|--packets]');
  if (args[0] === '--packets') {
    process.stdout.write(reviewPackets());
  } else {
    const report = args.length ? reviewInputs() : replay();
    process.stdout.write(JSON.stringify(report, null, 2) + '\n');
    if (report.mismatches) process.exitCode = 1;
  }
}
