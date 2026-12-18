import { emitBundle } from '../agents/index.mjs';
import { HOSTS, hookMapping } from '../../../hosts/registry.mjs';
import { write, writeJson } from '../export.mjs';
import { hookArguments } from '../launcher.mjs';
import { nativeTargets } from '../../native-release.mjs';
import { plugin } from './plugin.mjs';

// OpenCode reads the skills folder named in its configuration and loads a plugin from a folder:
// `plugin/` runs every package's hooks through that package's bundled runtime.
export function emit(item, packages, output, adapterRoot) {
  return emitBundle(item, packages, output, adapterRoot, 'opencode', HOSTS.opencode.skills);
}
export function finish(packages, output) {
  const hooks = packages.flatMap(item => item.manifest.hooks.filter(definition => hookMapping('opencode', definition))
    .map(definition => ({ event: definition.event, package: item.manifest.name, shell: definition.tool === 'shell',
      args: hookArguments('opencode', definition, item) })));
  const targets = Object.fromEntries(nativeTargets.map(({ platform, arch, target }) => [`${platform} ${arch}`, target]));
  writeJson(output, 'plugin/package.json', { name: 'craft-opencode', private: true, type: 'module', main: 'index.js' });
  write(output, 'plugin/index.js', plugin(hooks, targets, HOSTS.opencode.hookTimeout.seconds * 1000));
}
