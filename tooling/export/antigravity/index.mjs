import fs from 'node:fs';
import path from 'node:path';
import { hookMapping } from '../../../hosts/registry.mjs';
import { files } from '../../lib/capabilities.mjs';
import { preparePackage, report, rewriteLinks, write, writeJson } from '../export.mjs';
import { hookArguments, shellHook } from '../launcher.mjs';

// Events whose handlers sit in a `{matcher, hooks}` group; the others list handlers directly.
const GROUPED = new Set(['PreToolUse', 'PostToolUse']);
// Tools that reach a shell: a command, and input typed into one already running.
const SHELL_TOOLS = ['run_command', 'manage_task'];

// Antigravity runs a plugin's hooks from the plugin folder with `PLUGIN_ROOT` set; the variable
// is not substituted into the command, so the host shell reads it.
export function hooks(item) {
  const named = {};
  for (const definition of item.manifest.hooks) {
    const mapping = hookMapping('antigravity', definition);
    if (!mapping) continue;
    const handler = { type: 'command', command: shellHook('${PLUGIN_ROOT:-.}', hookArguments('antigravity', definition, item).join(' ')), timeout: 10 };
    const handlers = !GROUPED.has(mapping.name) ? [handler]
      : (definition.tool === 'shell' ? SHELL_TOOLS : ['*']).map(matcher => ({ matcher, hooks: [handler] }));
    named[`${item.manifest.name}-${definition.name}`] = { [mapping.name]: handlers };
  }
  return named;
}

// Antigravity loads a plugin's `rules/` in every session and reports a root `AGENTS.md` as never
// loaded; package instructions stay on demand, as on other hosts, under another name.
export const instructions = 'PACKAGE.md';

export function emit(item, packages, output) {
  const { manifest } = item;
  const destination = path.join(output, 'plugins', manifest.name);
  const skills = preparePackage(item, packages, destination, 'antigravity');
  const agents = path.join(destination, 'AGENTS.md');
  fs.renameSync(agents, path.join(destination, instructions));
  for (const file of files(destination).filter(file => file.endsWith('.md'))) {
    fs.writeFileSync(file, rewriteLinks(fs.readFileSync(file, 'utf8'), file, file,
      resolved => resolved === agents ? path.join(destination, instructions) : resolved));
  }
  // Workflows are exported as skills; the host reports Markdown workflows as never loaded.
  fs.rmSync(path.join(destination, 'workflows'), { recursive: true, force: true });
  writeJson(destination, 'plugin.json', { name: manifest.name, version: manifest.version, description: manifest.description, author: manifest.author });
  // Antigravity reads hooks only from `hooks.json` at a native plugin's root.
  if (manifest.hooks.length) writeJson(destination, 'hooks.json', hooks(item));
  if (manifest.mcp.length) writeJson(destination, 'mcp-declarations.json', { servers: manifest.mcp });
  const readme = fs.readFileSync(path.join(destination, 'README.md'), 'utf8');
  write(destination, 'README.md', `${readme}\n## Antigravity install\n\nFrom this folder's parent:\n\n\`\`\`text\nagy plugin install ./${manifest.name}\n\`\`\`\n`);
  const result = report(manifest, 'antigravity', skills, manifest.hooks.length ? 'native-hooks' : 'none', manifest.mcp.length ? 'declarations-only-not-registered' : 'none');
  return { ...result, instructions: 'PACKAGE.md-on-demand', limitations: [
    'Tool hooks take no context: standards and hints at an edit are not shown, and tool results add nothing.',
    'No compaction or subagent events: checkpoints before compaction, restore after it and delegated standards are not delivered.',
    'A hook that cannot start is ignored by the host; shell policy holds only while the bundled runtime or its launcher answers.',
    'On Windows the host runs hook commands with cmd, which the generated POSIX command does not support; hooks have not run there.',
    'A marketplace entry needs a hosted archive with its sha256; install each plugin from its folder.'
  ] };
}

export function finish() {}
