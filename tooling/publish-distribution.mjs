#!/usr/bin/env node
// CI-only candidate Git transport. Stable promotion is a separate release action.
// Build/checks happen in the workflow before this script runs.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { copy } from './export/export.mjs';

// `{packBytes}` of the published branch, or null when it already holds this tree.
export function publishDistribution(directory, remote, revision, environment = process.env) {
  const temporary = fs.mkdtempSync(path.join(os.tmpdir(), 'engineering-publish-'));
  try {
    copy(directory, temporary);
    const git = args => execFileSync('git', args, { cwd: temporary, env: environment, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
    git(['init', '--initial-branch=distribution-next']);
    git(['remote', 'add', 'origin', remote]);
    const latest = git(['ls-remote', 'origin', 'refs/heads/main']).split(/\s/)[0];
    if (latest !== revision) throw new Error('main advanced; refusing to publish a stale source revision');
    const previous = git(['ls-remote', 'origin', 'refs/heads/distribution-next']).split(/\s/)[0];
    git(['add', '--all']);
    const tree = git(['write-tree']).trim();
    if (previous) {
      git(['fetch', '--depth=1', 'origin', 'refs/heads/distribution-next']);
      if (git(['rev-parse', 'FETCH_HEAD^{tree}']).trim() === tree) return null;
    }
    // One parentless commit replaces the branch, so it holds one set of native binaries rather
    // than one more per publish. The lease refuses the push if the branch moved since it was read.
    const commit = git(['-c', 'user.name=github-actions[bot]', '-c', 'user.email=41898282+github-actions[bot]@users.noreply.github.com',
      'commit-tree', tree, '-m', `Generate Craft Capabilities from ${revision}`]).trim();
    // What a fresh clone of the branch downloads: this commit's objects, packed.
    const packBytes = execFileSync('git', ['pack-objects', '--revs', '--stdout', '-q'],
      { cwd: temporary, env: environment, input: `${commit}\n`, maxBuffer: 2 ** 30, stdio: ['pipe', 'pipe', 'pipe'] }).length;
    git(['push', `--force-with-lease=refs/heads/distribution-next:${previous}`, 'origin', `${commit}:refs/heads/distribution-next`]);
    return { packBytes };
  } finally {
    fs.rmSync(temporary, { recursive: true, force: true });
  }
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const repo = fileURLToPath(new URL('../', import.meta.url));
  const repository = process.env.GITHUB_REPOSITORY;
  const revision = process.env.PUBLISH_REVISION ?? process.env.GITHUB_SHA;
  const token = process.env.GH_TOKEN;
  if (process.env.GITHUB_ACTIONS !== 'true' || process.env.GITHUB_REF !== 'refs/heads/main'
    || !['push', 'workflow_dispatch'].includes(process.env.GITHUB_EVENT_NAME)
    || repository !== 'Aliaksie/engineering-pack' || !/^[a-f0-9]{40}$/.test(revision ?? '') || !token) {
    throw new Error('publishing requires an authorized main-branch GitHub Actions run');
  }
  const environment = { ...process.env,
    GIT_CONFIG_COUNT: '1',
    GIT_CONFIG_KEY_0: 'http.https://github.com/.extraheader',
    GIT_CONFIG_VALUE_0: `AUTHORIZATION: basic ${Buffer.from(`x-access-token:${token}`).toString('base64')}`
  };
  delete environment.GH_TOKEN;
  try {
    const published = publishDistribution(path.join(repo, 'dist/distribution'), `https://github.com/${repository}.git`, revision, environment);
    process.stdout.write(published ? `Published distribution-next from ${revision}: one commit, a fresh clone downloads ${(published.packBytes / 2 ** 20).toFixed(1)} MiB.\n` : 'Distribution-next is unchanged.\n');
  } catch (error) {
    // Never serialize subprocess options/environment containing transport credentials.
    process.stderr.write(`Distribution publish failed: ${error.stderr?.toString().trim() || error.message}\n`);
    process.exitCode = 1;
  }
}
