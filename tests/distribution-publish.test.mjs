import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { randomBytes } from 'node:crypto';
import { execFileSync, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import assert from 'node:assert/strict';
import { publishDistribution } from '../tooling/publish-distribution.mjs';

// Real Git against a local bare remote: no GitHub credentials or network access.
test('candidate publishing preserves stable distribution, skips unchanged trees, replaces history and removes old files', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'distribution-transport-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const remote = path.join(root, 'remote.git');
  const source = path.join(root, 'source');
  const bundle = path.join(root, 'bundle');
  fs.mkdirSync(source);
  fs.mkdirSync(bundle);
  const git = (args, cwd = source) => execFileSync('git', args, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
  git(['init', '--bare', remote]);
  git(['init', '--initial-branch=main']);
  fs.writeFileSync(path.join(source, 'source.md'), 'Canonical source.\n');
  git(['add', '.']);
  const commit = message => git(['-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-m', message]);
  commit('source');
  git(['remote', 'add', 'origin', remote]);
  git(['push', 'origin', 'main']);
  const revision = git(['rev-parse', 'HEAD']);
  git(['push', 'origin', 'HEAD:refs/heads/distribution']);
  const frozen = git(['--git-dir', remote, 'rev-parse', 'distribution']);
  fs.writeFileSync(path.join(bundle, 'obsolete.md'), 'Old generated file.\n');
  assert.equal(publishDistribution(bundle, remote, revision)?.packBytes > 0, true);
  const first = git(['--git-dir', remote, 'rev-parse', 'distribution-next']);
  assert.equal(publishDistribution(bundle, remote, revision), null);
  fs.unlinkSync(path.join(bundle, 'obsolete.md'));
  fs.writeFileSync(path.join(bundle, 'current.md'), 'New generated file.\n');
  assert.equal(publishDistribution(bundle, remote, revision)?.packBytes > 0, true);
  // Each publish is one parentless commit: the earlier candidate and its files are no longer reachable.
  assert.equal(git(['--git-dir', remote, 'rev-list', '--count', 'distribution-next']), '1');
  assert.notEqual(git(['--git-dir', remote, 'rev-parse', 'distribution-next']), first);
  assert.match(git(['--git-dir', remote, 'log', '-1', '--format=%s', 'distribution-next']), new RegExp(`from ${revision}$`));
  assert.equal(git(['--git-dir', remote, 'ls-tree', '--name-only', 'distribution-next']), 'current.md');
  fs.writeFileSync(path.join(source, 'source.md'), 'New source revision.\n');
  git(['add', '.']);
  commit('advance main');
  git(['push', 'origin', 'main']);
  const candidate = git(['--git-dir', remote, 'rev-parse', 'distribution-next']);
  assert.throws(() => publishDistribution(bundle, remote, revision), /stale/);
  assert.equal(git(['--git-dir', remote, 'rev-parse', 'distribution-next']), candidate);
  assert.equal(git(['--git-dir', remote, 'rev-parse', 'distribution']), frozen);
  assert.equal(git(['--git-dir', remote, 'ls-tree', '--name-only', 'distribution']), 'source.md');
});

test('two publishes leave a fresh full clone with one set of executables', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'distribution-history-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const remote = path.join(root, 'remote.git'), source = path.join(root, 'source'), bundle = path.join(root, 'bundle');
  fs.mkdirSync(source); fs.mkdirSync(bundle);
  const git = (args, cwd = source) => execFileSync('git', args, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
  git(['init', '--bare', remote]);
  git(['init', '--initial-branch=main']);
  git(['-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '--allow-empty', '-m', 'source']);
  git(['push', remote, 'main']);
  const revision = git(['rev-parse', 'HEAD']);
  // Random bytes do not compress, as a new build of the executable shares little with the last.
  const size = 200_000;
  const publish = () => {
    const executable = randomBytes(size);
    fs.writeFileSync(path.join(bundle, 'craft'), executable);
    const { packBytes } = publishDistribution(bundle, remote, revision);
    const clone = fs.mkdtempSync(path.join(root, 'clone-'));
    // Through the transport: a plain local clone copies every object, reachable or not.
    git(['clone', '--quiet', '--no-local', '--single-branch', '--branch', 'distribution-next', remote, clone]);
    assert.deepEqual(fs.readFileSync(path.join(clone, 'craft')), executable);
    assert.equal(git(['rev-list', '--count', '--all'], clone), '1');
    const pack = path.join(clone, '.git/objects/pack');
    const downloaded = fs.readdirSync(pack).filter(name => name.endsWith('.pack')).reduce((sum, name) => sum + fs.statSync(path.join(pack, name)).size, 0);
    return { packBytes, downloaded };
  };
  for (const { packBytes, downloaded } of [publish(), publish()]) {
    for (const bytes of [packBytes, downloaded]) assert.ok(bytes >= size && bytes < size * 1.1, `${bytes}`);
  }
});

test('publisher CLI refuses local or untrusted workflow execution', () => {
  const script = fileURLToPath(new URL('../tooling/publish-distribution.mjs', import.meta.url));
  const result = spawnSync(process.execPath, [script], {
    env: { ...process.env, GITHUB_ACTIONS: 'false', GH_TOKEN: '' }, encoding: 'utf8'
  });
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /authorized main-branch/);
});

test('candidate publishing refuses to replace a branch that moved after it was read', t => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'distribution-lease-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const remote = path.join(root, 'remote.git'), source = path.join(root, 'source'), bundle = path.join(root, 'bundle');
  fs.mkdirSync(source); fs.mkdirSync(bundle);
  const git = (args, cwd = source) => execFileSync('git', args, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim();
  const identity = ['-c', 'user.name=Test', '-c', 'user.email=test@example.invalid'];
  git(['init', '--bare', remote]);
  git(['init', '--initial-branch=main']);
  fs.writeFileSync(path.join(source, 'source.md'), 'Canonical source.\n');
  git(['add', '.']); git([...identity, 'commit', '-m', 'source']);
  git(['remote', 'add', 'origin', remote]); git(['push', 'origin', 'main']);
  const revision = git(['rev-parse', 'HEAD']);
  fs.writeFileSync(path.join(bundle, 'candidate.md'), 'First.\n');
  assert.equal(publishDistribution(bundle, remote, revision)?.packBytes > 0, true);
  // Another writer moves the branch right after this publisher read its tip: the remote's
  // upload-pack is wrapped to do that once it has answered the second read, the tip's.
  const other = git([...identity, 'commit-tree', git(['write-tree']), '-m', 'other writer']);
  git(['push', 'origin', `${other}:refs/heads/scratch`]);
  // Git runs the wrapper through sh, which reads a backslash as an escape: give it forward slashes.
  const shell = file => file.replaceAll('\\', '/');
  const wrapper = shell(path.join(root, 'upload-pack.sh')), count = shell(path.join(root, 'reads'));
  fs.writeFileSync(wrapper, `#!/bin/sh\ngit upload-pack "$@"\nstatus=$?\necho >> "${count}"\n`
    + `if [ "$(wc -l < "${count}" | tr -d ' ')" = 2 ]; then git --git-dir "${shell(remote)}" update-ref refs/heads/distribution-next ${other}; fi\nexit $status\n`, { mode: 0o755 });
  fs.writeFileSync(path.join(bundle, 'candidate.md'), 'Second.\n');
  const environment = { ...process.env, GIT_CONFIG_COUNT: '1', GIT_CONFIG_KEY_0: 'remote.origin.uploadpack', GIT_CONFIG_VALUE_0: wrapper };
  assert.throws(() => publishDistribution(bundle, remote, revision, environment), /stale info|rejected/);
  assert.equal(git(['--git-dir', remote, 'rev-parse', 'distribution-next']), other);
});
