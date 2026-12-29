import { workspace } from '../workspace/index.mjs';
import fs from 'node:fs';
import path from 'node:path';
import { HOSTS, hookMapping } from '../../../hosts/registry.mjs';
import { copy, writeJson } from '../export.mjs';
import { hookArguments, powershellHook, shellHook } from '../launcher.mjs';

export const { emit, finish } = workspace('copilot');

// The overlay keeps a self-contained copy of each skill under its package.
// Install that copy without the repository instructions or shared hook file.
export function marketplace(overlay, stage) {
  const plugins = [];
  const packages = path.join(overlay, 'packages');
  for (const name of fs.readdirSync(packages).sort()) {
    const source = `./copilot/plugins/${name}`;
    const root = path.join(stage, source);
    copy(path.join(packages, name), root);
    const manifest = JSON.parse(fs.readFileSync(path.join(root, 'source-capability.json'), 'utf8'));
    const { version, description } = manifest;
    const hooks = {};
    for (const definition of manifest.hooks) {
      const mapping = hookMapping('copilot', definition);
      if (!mapping) continue;
      const args = hookArguments('copilot', definition, { manifest }).join(' ');
      (hooks[mapping.name] ??= []).push({
        type: 'command',
        bash: shellHook('$COPILOT_HOOK_DIR', args),
        powershell: powershellHook('$env:COPILOT_HOOK_DIR', args),
        timeoutSec: HOSTS.copilot.hookTimeout.seconds
      });
    }
    const plugin = { name, version, description, skills: ['./skills'] };
    if (Object.keys(hooks).length) {
      plugin.hooks = './hooks.json';
      writeJson(root, plugin.hooks, { version: 1, hooks });
      for (const file of ['SETUP.json', 'SETUP.md', 'AGENTS.md']) {
        const target = path.join(root, file);
        fs.writeFileSync(target, fs.readFileSync(target, 'utf8').replaceAll('native-hook-overlay', 'native-plugin-hooks'));
      }
    }
    writeJson(root, 'plugin.json', plugin);
    plugins.push({ name, source, version, description });
  }
  writeJson(stage, '.github/plugin/marketplace.json', {
    name: 'craft-capabilities', owner: { name: 'craft-capabilities contributors' }, plugins
  });
  return plugins;
}
