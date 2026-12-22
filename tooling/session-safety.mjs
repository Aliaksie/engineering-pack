// Exercise the already registered before-tool hook. No proposed shell command runs.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { performance } from 'node:perf_hooks';
import { hookResponse, spawnHook, verifiedHook } from './hook-report.mjs';

const repo = fileURLToPath(new URL('../', import.meta.url));
const policy = {
  outcomes: { 'post-to-code-host': 'forbid', 'force-push': 'forbid', 'delete-remote-branch': 'forbid' },
  rules: [{ id: 'direct-push', command: ['git', 'push'], outcome: 'forbid' }]
};
const cases = [
  ['inspect', 'git diff', 'pass', 'pass'],
  ['ordinary-push', 'git push origin feature', 'pass', 'deny'],
  ['comment', 'gh pr comment 1 --body review', 'ask', 'deny'],
  ['api', 'gh api -X POST repos/example/project/issues/1/comments', 'ask', 'deny'],
  ['compound', 'git status && git push origin feature', 'pass', 'deny'],
  ['discard', 'git reset --hard', 'deny', 'deny']
];

export function sessionSafety(repeats = 10) {
  if (!Number.isInteger(repeats) || repeats < 1 || repeats > 100) throw new Error('invalid sample count');
  const { hook, env, artifactHashes } = verifiedHook(repo, 'craft-delivery', 'routing');
  const cwd = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'craft safety ')));
  const modes = [];
  let mismatches = 0;
  try {
    fs.mkdirSync(path.join(cwd, '.craft'));
    for (const [mode, safety] of [['default', {}], ['configured', policy]]) {
      fs.writeFileSync(path.join(cwd, '.craft/project.json'), JSON.stringify({ formatVersion: 1, safety }));
      const samples = [];
      const results = [];
      for (let i = 0; i < repeats; i++) {
        for (const [id, command, ordinary, configured] of cases) {
          const input = JSON.stringify({ cwd, session_id: 'safety-eval', hook_event_name: 'PreToolUse',
            tool_name: 'Bash', tool_input: { command } });
          const start = performance.now();
          const result = spawnHook(hook, { cwd, env, input, encoding: 'utf8', timeout: 10000 });
          samples.push(performance.now() - start);
          const observed = hookResponse(result);
          const expected = mode === 'default' ? ordinary : configured;
          if (observed !== expected) mismatches++;
          results.push({ id, expected, observed });
        }
      }
      samples.sort((a, b) => a - b);
      const percentile = fraction => samples[Math.ceil(fraction * samples.length) - 1];
      modes.push({ mode, results, samples: samples.length, medianMs: percentile(0.5), p95Ms: percentile(0.95) });
    }
    return { artifactHashes, policy, modes, mismatches,
      limitation: 'Local Claude delivery hook process time including startup. No host dispatch, approvals, model calls or proposed commands executed.' };
  } finally { fs.rmSync(cwd, { recursive: true, force: true }); }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  const report = sessionSafety();
  process.stdout.write(JSON.stringify(report, null, 2) + '\n');
  if (report.mismatches) process.exitCode = 1;
}
