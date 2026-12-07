import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { HOSTS } from '../hosts/registry.mjs';

// Rules of the Agent Skills specification (https://agentskills.io/specification) that a host
// relies on to discover a skill by its folder: hosts such as OpenCode take the ID from the path.
const repo = fileURLToPath(new URL('../', import.meta.url));
const ALLOWED = new Set(['name', 'description', 'license', 'allowed-tools', 'metadata', 'compatibility']);
const NAME = /^[a-z0-9]+(?:-[a-z0-9]+)*$/;

function adapters() {
  const dist = path.join(repo, 'dist');
  return fs.readdirSync(dist, { withFileTypes: true })
    .filter(entry => entry.isDirectory() && fs.existsSync(path.join(dist, entry.name, '.capability-build.json')))
    .map(entry => {
      const root = path.join(dist, entry.name);
      return { root, adapter: JSON.parse(fs.readFileSync(path.join(root, '.capability-build.json'), 'utf8')).adapter };
    });
}

// Skill folders of one export; a nested export (the distribution's host folders) is checked on its own.
function skillFolders(root, folder = root) {
  const found = [];
  for (const entry of fs.readdirSync(folder, { withFileTypes: true })) {
    if (!entry.isDirectory() || entry.name === 'node_modules') continue;
    const child = path.join(folder, entry.name);
    if (fs.existsSync(path.join(child, '.capability-build.json'))) continue;
    if (fs.existsSync(path.join(child, 'SKILL.md'))) found.push(child);
    else found.push(...skillFolders(root, child));
  }
  return found;
}

function properties(file) {
  const match = /^---\n([\s\S]*?)\n---\n/.exec(fs.readFileSync(file, 'utf8'));
  assert.ok(match, `${file}: missing frontmatter`);
  const fields = {};
  for (const line of match[1].split('\n')) {
    const field = /^([A-Za-z][\w-]*):\s*(.*)$/.exec(line);
    if (!field) continue;
    fields[field[1]] = field[2].startsWith('"') ? JSON.parse(field[2]) : field[2];
  }
  return fields;
}

test('every exported skill folder satisfies the Agent Skills naming and metadata rules', () => {
  const exports = adapters();
  assert.ok(exports.length > 1, 'build the exports before running this suite');
  for (const { root, adapter } of exports) {
    const folders = skillFolders(root);
    assert.ok(folders.length, `${adapter}: no skills exported`);
    for (const folder of folders) {
      const label = path.relative(repo, folder);
      const fields = properties(path.join(folder, 'SKILL.md'));
      const unexpected = Object.keys(fields).filter(key => !ALLOWED.has(key));
      assert.deepEqual(unexpected, [], `${label}: fields outside the specification`);
      assert.ok(NAME.test(fields.name ?? '') && fields.name.length <= 64, `${label}: invalid name ${fields.name}`);
      assert.equal(path.basename(folder), fields.name, `${label}: folder must match its name`);
      assert.ok(fields.description?.trim(), `${label}: description required`);
      assert.ok(fields.description.length <= 1024, `${label}: description over 1024 characters`);
    }
  }
});

test('hosts without plugin namespaces get one owner for each skill ID across installed packages', () => {
  for (const { root, adapter } of adapters()) {
    if (HOSTS[adapter]?.listing?.names === 'plugin') continue;
    const owners = new Map();
    for (const folder of skillFolders(root)) {
      const parts = path.relative(root, folder).split(path.sep);
      const at = parts.findIndex(part => part === 'packages' || part === 'plugins');
      if (at < 0) continue; // Flat discovery folders mirror the package copies.
      const name = path.basename(folder);
      owners.set(name, new Set([...(owners.get(name) ?? []), parts[at + 1]]));
    }
    assert.ok(owners.size, `${adapter}: no package skill copies found`);
    for (const [name, packages] of owners) {
      assert.equal(packages.size, 1, `${adapter}: ${name} is exported by ${[...packages].join(', ')}`);
    }
    for (const folder of skillFolders(root)) {
      assert.ok(owners.has(path.basename(folder)), `${path.relative(repo, folder)}: no package owns this skill`);
    }
  }
});

// A host without hooks gives the model only the skill text, so a command written against
// `<package-root>` must say where that is from the skill folder and reach the bundled executable.
test('a skill that runs Craft names a package root that holds the bundled executable', () => {
  let checked = 0;
  for (const { root, adapter } of adapters()) {
    for (const folder of skillFolders(root)) {
      const text = fs.readFileSync(path.join(folder, 'SKILL.md'), 'utf8');
      const launchers = new Set([...text.matchAll(/<package-root>\/support\/(craft(?:-[a-z]+)?)\b/g)].map(match => match[1]));
      if (!launchers.size) continue;
      const label = path.relative(repo, folder);
      const named = /`([^`]+)` is the package root, relative to this skill's directory/.exec(text);
      assert.ok(named, `${label}: <package-root> is used but not defined`);
      for (const launcher of launchers) {
        assert.ok(fs.existsSync(path.join(folder, named[1], 'support', launcher)), `${adapter}: ${label}: ${named[1]}/support/${launcher} does not exist`);
      }
      checked++;
    }
  }
  assert.ok(checked, 'no exported skill runs Craft');
});

// Only the hooks name the launcher, and a host may run none, so skill text never asks the model
// to run a bare `craft <command>`: no host puts `craft` on PATH.
test('exported skills name Craft commands through the bundled executable', () => {
  for (const { root, adapter } of adapters()) {
    for (const folder of skillFolders(root)) {
      const files = fs.readdirSync(folder, { recursive: true }).filter(file => file.endsWith('.md'));
      for (const file of files) {
        const text = fs.readFileSync(path.join(folder, file), 'utf8');
        assert.ok(!/`craft [a-z]/.test(text), `${adapter}: ${path.relative(repo, path.join(folder, file))}: names a bare craft command`);
      }
    }
  }
});
