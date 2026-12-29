import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { createHash } from 'node:crypto';
import path from 'node:path';
import os from 'node:os';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import assert from 'node:assert/strict';
import { copy } from '../tooling/export/export.mjs';
import { assembleDistribution } from '../tooling/distribution.mjs';
import { validateMarketplace } from '../tooling/validate-marketplace.mjs';
import { build } from '../tooling/build.mjs';
import { PACKAGE_FILES } from '../tooling/export/package-files.mjs';
import { files, loadCapabilities, packageExecutables } from '../tooling/lib/capabilities.mjs';

const repo = fileURLToPath(new URL('../', import.meta.url));
const read = file => JSON.parse(fs.readFileSync(file, 'utf8'));

test('Codex marketplace resolves every plugin within the generated bundle', () => {
  const root = path.join(repo, 'dist/codex');
  const catalog = read(path.join(root, '.agents/plugins/marketplace.json'));
  assert.equal(catalog.name, 'engineering-pack');
  assert.deepEqual(catalog.plugins.map(p => p.name).sort(), loadCapabilities(repo).map(p => p.manifest.name).sort());
  for (const plugin of catalog.plugins) {
    assert.equal(plugin.source.source, 'local');
    assert.ok(plugin.source.path.startsWith('./'));
    const manifest = read(path.join(root, plugin.source.path, '.codex-plugin/plugin.json'));
    assert.equal(manifest.name, plugin.name);
    assert.equal(plugin.policy.installation, 'AVAILABLE');
    assert.ok(fs.existsSync(path.join(root, plugin.source.path, 'skills')));
  }
});

// `craft doctor` compares an install with this record: every package must ship one that is true.
test('every exported package records the digest of each file it ships', () => {
  for (const target of ['claude', 'codex', 'cursor', 'copilot', 'opencode', 'distribution']) {
    const root = path.join(repo, 'dist', target);
    const records = files(root).filter(file => file.endsWith(path.normalize(`/${PACKAGE_FILES}`)));
    const launchers = files(root).filter(file => /[\\/]support[\\/]craft(?:-artifacts)?$/.test(file));
    assert.ok(records.length > 0, target);
    assert.equal(records.length, launchers.length, `${target}: one record per package`);
    for (const record of records) {
      const base = path.dirname(path.dirname(record));
      const shipped = files(base).filter(file => file !== record && path.basename(file) !== '.DS_Store')
        .map(file => [path.relative(base, file).split(path.sep).join('/'), file])
        .filter(([name]) => !/^support\/(?:native|artifacts)-bin\//.test(name))
        .map(([name, file]) => [name, createHash('sha256').update(fs.readFileSync(file)).digest('hex')]);
      assert.deepEqual(read(record).files, Object.fromEntries(shipped), record);
    }
  }
});

test('new distributions are reproducible and do not activate hooks or MCP', t => {
  const fixture = fs.mkdtempSync(path.join(os.tmpdir(), 'engineering-distributions-'));
  t.after(() => fs.rmSync(fixture, { recursive: true, force: true }));
  for (const directory of ['packages', 'hosts', 'tooling/export', 'docs', 'schemas']) copy(path.join(repo, directory), path.join(fixture, directory));
  fs.copyFileSync(path.join(repo,'package.json'), path.join(fixture,'package.json'));
  for (const host of ['gemini-extension', 'jetbrains']) {
    build(fixture, host);
    const root = path.join(fixture, 'dist', host);
    const snapshot = () => files(root).map(file => [path.relative(root, file), fs.readFileSync(file, 'utf8')]);
    const before = snapshot();
    build(fixture, host);
    assert.deepEqual(snapshot(), before);
    const report = read(path.join(root, 'adapter-report.json'));
    assert.ok(report.packages.every(p => p.adapter === host));
    assert.ok(report.packages.every(p => ['none', 'unsupported-not-installed'].includes(p.hooks)));
    assert.ok(!files(root).some(file => /(?:hooks\.json|settings\.json|mcp\.json)$/.test(file)));
  }
  const gemini = path.join(repo, 'dist/gemini-extension');
  const manifest = read(path.join(gemini, 'gemini-extension.json'));
  assert.equal(manifest.name, 'engineering-pack');
  assert.equal(manifest.version, read(path.join(repo,'package.json')).version);
  assert.ok(fs.existsSync(path.join(gemini, manifest.contextFileName)));
  const skills = fs.readdirSync(path.join(gemini, 'skills'));
  assert.equal(skills.length, loadCapabilities(repo).reduce((sum, p) => sum + p.manifest.skills.length + p.manifest.workflows.length, 0));
  const rule = fs.readFileSync(path.join(repo, 'dist/jetbrains/.aiassistant/rules/engineering-pack.md'), 'utf8');
  assert.match(rule, /Generated from craft-engineering:foundations/);
  assert.match(rule, /design-principles/);
});

test('GitHub branch exposes all native entry points and reproducible plugin sources', t => {
  const fixture = fs.mkdtempSync(path.join(os.tmpdir(), 'github-distribution-'));
  t.after(() => fs.rmSync(fixture, { recursive: true, force: true }));
  for (const host of ['gemini-extension', 'copilot', 'claude', 'codex', 'jetbrains', 'antigravity', 'opencode']) copy(path.join(repo, 'dist', host), path.join(fixture, 'dist', host));
  fs.copyFileSync(path.join(repo,'package.json'),path.join(fixture,'package.json'));
  const output = assembleDistribution(fixture);
  const snapshot = () => files(output).map(file => [path.relative(output, file), fs.readFileSync(file, 'utf8')]);
  const before = snapshot();
  assembleDistribution(fixture);
  assert.deepEqual(snapshot(), before);
  assert.deepEqual(validateMarketplace(output), []);
  assert.ok(fs.existsSync(path.join(output, 'gemini-extension.json')));
  assert.ok(fs.existsSync(path.join(output, 'jetbrains/.aiassistant/rules/engineering-pack.md')));
  const codex = read(path.join(output, '.agents/plugins/marketplace.json'));
  for (const plugin of codex.plugins) {
    assert.equal(read(path.join(output, plugin.source.path, '.codex-plugin/plugin.json')).name, plugin.name);
    const launcher = `support/${packageExecutables(read(path.join(repo, 'packages', plugin.name, 'capability.json')))[0]}`;
    assert.ok(fs.existsSync(path.join(output, plugin.source.path, launcher)), plugin.name);
  }
  for (const name of fs.readdirSync(path.join(output, 'antigravity/plugins'))) {
    const plugin = path.join(output, 'antigravity/plugins', name);
    assert.equal(read(path.join(plugin, 'plugin.json')).name, name);
    assert.equal(fs.existsSync(path.join(plugin, 'hooks.json')), read(path.join(repo, 'packages', name, 'capability.json')).hooks.length > 0, name);
    assert.ok(fs.existsSync(path.join(plugin, `support/${packageExecutables(read(path.join(repo, 'packages', name, 'capability.json')))[0]}`)), name);
  }
  const catalog = read(path.join(output, '.github/plugin/marketplace.json'));
  assert.equal(catalog.name, 'craft-capabilities');
  assert.deepEqual(catalog.plugins.map(p => p.name), loadCapabilities(repo).map(p => p.manifest.name).sort());
  for (const { name, source, version } of catalog.plugins) {
    assert.equal(source, `./copilot/plugins/${name}`);
    const plugin = path.join(output, source);
    const manifest = read(path.join(plugin, 'plugin.json'));
    assert.equal(manifest.name, name);
    assert.equal(manifest.version, version);
    assert.ok(fs.readdirSync(path.join(plugin, manifest.skills[0])).length);
    const capability = read(path.join(plugin, 'source-capability.json'));
    assert.ok(fs.existsSync(path.join(plugin, 'support', packageExecutables(capability)[0])));
    assert.equal(Boolean(manifest.hooks), capability.hooks.length > 0);
    if (!manifest.hooks) continue;
    const { hooks } = read(path.join(plugin, manifest.hooks));
    const commands = Object.values(hooks).flat();
    const overlay = read(path.join(fixture, 'dist/copilot/.github/hooks/craft-capabilities.json'));
    const events = Object.entries(overlay.hooks).flatMap(([event, entries]) =>
      entries.filter(entry => entry.bash.includes(`--package ${name} `)).map(() => event));
    assert.deepEqual(Object.entries(hooks).flatMap(([event, entries]) => entries.map(() => event)).sort(), events.sort());
    for (const { bash, powershell } of commands) {
      assert.ok(bash.includes('$COPILOT_HOOK_DIR') && powershell.includes('$env:COPILOT_HOOK_DIR'));
      for (const command of [bash, powershell]) {
        assert.ok(command.includes('hook copilot ') && command.includes(`--package ${name} `));
        assert.ok(!command.includes('./packages/'));
      }
    }
    if (name === 'craft-delivery' && process.platform !== 'win32') {
      const installed = path.join(fixture, 'installed plugin');
      copy(plugin, installed);
      fs.writeFileSync(path.join(installed, 'support/craft'), '#!/bin/sh\necho "$PWD $*"\n');
      const result = execFileSync('bash', ['-c', hooks.sessionStart[0].bash], {
        cwd: fixture, encoding: 'utf8', env: { ...process.env, COPILOT_HOOK_DIR: installed, CRAFT_NATIVE_BINARY: '' }
      });
      assert.ok(result.includes('hook copilot session-start --package craft-delivery'), result);
    }
  }
  // Stable promotes candidate bytes unchanged: links must name the release, not a channel.
  const version = read(path.join(fixture, 'package.json')).version;
  const remoteLinks = files(output).filter(file => file.endsWith('.md')).flatMap(file => fs.readFileSync(file, 'utf8').match(/https:\/\/github\.com\/Aliaksie\/engineering-pack\/blob\/[^)\s]*/g) ?? []);
  assert.ok(remoteLinks.length > 0);
  const released = new RegExp(`^https://github\\.com/Aliaksie/engineering-pack/blob/v${version.replaceAll('.', '\\.')}/(?:docs|schemas)/`);
  for (const link of remoteLinks) {
    assert.match(link, released);
    const target = link.slice(link.indexOf(`/v${version}/`) + `/v${version}/`.length).split('#')[0];
    assert.ok(fs.existsSync(path.join(repo, ...target.split('/').map(decodeURIComponent))), `${link} has no source file`);
  }
  assert.ok(!files(output).some(file => path.relative(output, file) !== path.join('.github', 'plugin', 'marketplace.json') && /(?:^|[/\\])(?:\.git|\.plan|node_modules|\.github)(?:[/\\]|$)/.test(path.relative(output, file))));
  fs.unlinkSync(path.join(output, '.engineering-distribution.json'));
  assert.throws(() => assembleDistribution(fixture), /unmanaged/);
});

test('GitHub branch rejects plugin links to generated files outside the plugin', t => {
  const fixture = fs.mkdtempSync(path.join(os.tmpdir(), 'github-distribution-'));
  t.after(() => fs.rmSync(fixture, { recursive: true, force: true }));
  for (const host of ['gemini-extension', 'copilot', 'claude', 'codex', 'jetbrains', 'antigravity', 'opencode']) copy(path.join(repo, 'dist', host), path.join(fixture, 'dist', host));
  fs.copyFileSync(path.join(repo, 'package.json'), path.join(fixture, 'package.json'));
  const plugin = read(path.join(fixture, 'dist/claude/.claude-plugin/marketplace.json')).plugins[0].source;
  fs.writeFileSync(path.join(fixture, 'dist/claude', plugin, 'EXTRA.md'), '[report](../../adapter-report.json)\n');
  assert.throws(() => assembleDistribution(fixture), /adapter-report\.json, which has no source path/);
  assert.ok(!fs.existsSync(path.join(fixture, 'dist/distribution')));
});
