import fs from 'node:fs';
import path from 'node:path';
import { files, frontmatter, packageExecutables, stringify } from '../lib/capabilities.mjs';
import { HOSTS, hookMapping } from '../../hosts/registry.mjs';
import { emitLaunchers, hookArguments, powershellHook, shellHook } from './launcher.mjs';
import { setupControls } from '../../hosts/onboarding.mjs';
import { featureSupport, planningSupport } from '../../hosts/capabilities.mjs';

// Session observation, display and native commands per host; `craft statusline` embeds the same table.
const SESSION = JSON.parse(fs.readFileSync(new URL('../../hosts/session.json', import.meta.url), 'utf8'));

// The one package rule every skill carries inline, so no skill needs a second read first.
export const PERMISSION = "Craft guidance grants no permission: the project's instructions and the user's scope decide.";

export function write(root, file, text) {
  const target = path.join(root, file);
  fs.mkdirSync(path.dirname(target), { recursive: true });
  fs.writeFileSync(target, text);
}
export const writeJson = (root, file, value) => write(root, file, stringify(value));
export function copy(source, target) {
  fs.mkdirSync(target, { recursive: true });
  for (const file of files(source)) {
    const dest = path.join(target, path.relative(source, file));
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    fs.copyFileSync(file, dest);
    fs.chmodSync(dest, fs.statSync(file).mode & 0o777);
  }
}

// Hosts that list plugin skills as `<package>:<skill>` keep the bare skill name; hosts with one
// flat skill folder need the package prefix to keep names unique.
export const pluginNames = platform => HOSTS[platform]?.listing?.names === 'plugin';
export function skillName(pkg, name, platform) {
  return pluginNames(platform) ? name : `${pkg}-${name}`;
}

export function renderText(text, packages, platform) {
  for (const { manifest } of packages) {
    const components = [...manifest.skills.map((entry) => path.basename(entry)), ...manifest.workflows.map((entry) => `workflow-${path.basename(entry, '.md')}`)];
    for (const name of components) {
      if (!pluginNames(platform)) text = text.replaceAll(`${manifest.name}:${name}`, `${manifest.name}-${name}`);
    }
  }
  return text;
}

// Rebase actual Markdown links when native skill names change. Logical prose references
// and filesystem references are different concerns.
// The repository files a release tag names; links to them stay valid wherever an export lands.
export const releaseSource = version => `https://github.com/Aliaksie/engineering-pack/blob/v${version}`;

export function rewriteLinks(text, sourceFile, targetFile, mapTarget, paths = path) {
  return text.replace(/\]\(([^)\s]+)\)/g, (match, href) => {
    if (/^(?:[a-z]+:|#)/i.test(href)) return match;
    const hash = href.indexOf('#');
    const pathname = hash === -1 ? href : href.slice(0, hash);
    const fragment = hash === -1 ? '' : href.slice(hash);
    if (!pathname) return match;
    const resolved = paths.resolve(paths.dirname(sourceFile), pathname);
    const mapped = mapTarget(resolved);
    // Windows drive letters are filesystem roots, not URL schemes.
    const mappedHref = !paths.isAbsolute(mapped) && /^[a-z]+:/i.test(mapped) ? mapped : paths.relative(paths.dirname(targetFile), mapped).split(paths.sep).join('/');
    return `](${mappedHref}${fragment})`;
  });
}

function packageDocument(text, sourceFile, targetFile, item, packages, destination, platform) {
  return rewriteLinks(renderText(text, packages, platform), sourceFile, targetFile, (resolved) => {
    const relative = path.relative(item.root, resolved);
    // Files outside the package (e.g. shared docs) retain the package's root-relative layout.
    const parts = relative.split(path.sep);
    if (parts[0] === 'skills' && parts.length > 1 && !pluginNames(platform)) {
      parts[1] = skillName(item.manifest.name, parts[1], platform);
    }
    if (relative === 'capability.json') return path.join(destination, 'source-capability.json');
    return path.resolve(destination, ...parts);
  });
}

export function preparePackage(item, packages, destination, platform) {
  copy(item.root, destination);
  fs.renameSync(path.join(destination, 'capability.json'), path.join(destination, 'source-capability.json'));
  const { manifest } = item;
  // Render qualified references throughout documents, including supporting references.
  for (const file of files(destination).filter((file) => file.endsWith('.md'))) {
    fs.writeFileSync(file, packageDocument(fs.readFileSync(file, 'utf8'), path.join(item.root, path.relative(destination, file)), file, item, packages, destination, platform));
  }
  const skillsDir = path.join(destination, 'skills');
  const entries = [];
  for (const folder of manifest.skills) {
    const info = frontmatter(fs.readFileSync(path.join(item.root, folder, 'SKILL.md'), 'utf8'));
    entries.push({ name: info.name, info, source: path.join(item.root, folder) });
  }
  for (const workflow of manifest.workflows) {
    const info = frontmatter(fs.readFileSync(path.join(item.root, workflow), 'utf8'));
    entries.push({ name: `workflow-${info.name}`, info, file: path.join(item.root, workflow) });
  }
  fs.rmSync(skillsDir, { recursive: true, force: true });
  for (const entry of entries) {
    const name = skillName(manifest.name, entry.name, platform);
    const target = path.join(skillsDir, name);
    if (entry.source) copy(entry.source, target);
    const sourceFile = entry.source ? path.join(entry.source, 'SKILL.md') : entry.file;
    let body = packageDocument(entry.info.body, sourceFile, path.join(target, 'SKILL.md'), item, packages, destination, platform);
    // Bare local skill citations are logical IDs in source. Avoid touching file/reference paths.
    if (!pluginNames(platform)) for (const local of manifest.skills) {
      const id = path.basename(local);
      body = body.replaceAll(`\`${id}\``, `\`${manifest.name}-${id}\``);
    }
    write(target, 'SKILL.md', `---\nname: ${name}\ndescription: ${JSON.stringify(entry.info.description)}\n---\n\n<!-- Generated from packages/; edit the portable source and rebuild. -->\n\n${PERMISSION}\n\n${body.trim()}\n`);
    for (const file of files(target).filter((file) => file.endsWith('.md') && path.basename(file) !== 'SKILL.md')) {
      fs.writeFileSync(file, packageDocument(fs.readFileSync(file, 'utf8'), path.join(entry.source, path.relative(target, file)), file, item, packages, destination, platform));
    }
  }
  // Native tools and the status line run through the package launcher even where no hook is registered.
  emitLaunchers(item, destination, platform);
  return entries.map((entry) => skillName(manifest.name, entry.name, platform));
}

export function emitHooks(item, destination, platform) {
  if (!item.manifest.hooks.length) return;
  emitLaunchers(item, destination, platform);
  const rootVariable = platform === 'claude' ? '${CLAUDE_PLUGIN_ROOT}' : '${PLUGIN_ROOT}';
  const events = {};
  for (const definition of item.manifest.hooks) {
    const mapping = hookMapping(platform, definition);
    if (!mapping) continue;
    const args = hookArguments(platform, definition, item).join(' ');
    // The host shell starts the bundled runtime itself. Codex runs hooks in the session shell
    // and sets PLUGIN_ROOT only in the environment;
    // on Windows that shell is PowerShell, which takes `commandWindows` instead.
    const hooks = [{ type: 'command', command: shellHook(rootVariable, args),
      ...(platform === 'codex' ? { commandWindows: powershellHook('$env:PLUGIN_ROOT', args) } : {}) }];
    const matcher = mapping.matcher ?? (definition.tool === 'shell' ? '^Bash$' : undefined);
    (events[mapping.name] ??= []).push({ ...(matcher ? { matcher } : {}), hooks });
  }
  if (platform === 'claude' || platform === 'codex') writeJson(destination, 'platform-hooks/hooks.json', { hooks: events });
}

export function mcpServers(manifest, platform) {
  return Object.fromEntries(manifest.mcp.map(({ name, transport, ...config }) => [name,
    transport === 'http' ? { type: platform === 'claude' ? 'http' : 'streamable-http', ...config } : { type: 'stdio', ...config }
  ]));
}

// The explicit status read an installed package offers on this host; none for a package
// that bundles no `craft`, since it has no session role.
export const sessionAdvice = (host, manifest) => !packageExecutables(manifest).includes('craft') ? null
  : ({ entry: 'support/craft', args: ['statusline', host, '--package', manifest.name], ...SESSION[host],
    setup: { entry: 'support/craft', args: ['host-setup', '--host', host, '--package', manifest.name],
      apply: host === 'claude' ? 'explicit-display-only' : 'manual-native-controls', permissionSuggestions: 'explicit-only; never applied' },
    activation: 'explicit-only; no statusline settings or hooks changed' });

// What a host's hook table leaves out, read from the table so the report changes with it. Which
// host builds ran each Craft release is recorded under Verified hosts in docs/INSTALL.md.
export function hookLimits(platform) {
  const events = HOSTS[platform]?.events ?? {};
  if (!Object.keys(events).length) return ['Lifecycle hooks are not installed: guidance only, and no safety policy is enforced.'];
  const shows = event => events[event]?.context || events[event]?.nextCall;
  return [
    ...(!events['before-tool']?.deny ? ['No tool call can be refused: the safety policy is not enforced.']
      : !events['before-tool'].ask ? [`A hook cannot hand a tool call to the user: a safety rule that asks first refuses the call and says how the user runs it, ${HOSTS[platform].userShell ? `after \`${HOSTS[platform].userShell.prefix}\` in the session or ` : ''}in their own terminal.`] : []),
    ...(!shows('before-prompt') ? [`Prompt routing does not reach the model: ${events['before-prompt']?.name ?? 'no prompt event'} takes no context; a task resume comes with the next tool result.`] : []),
    ...(!shows('after-compact') ? ['No event after compaction takes context: a task resume comes at the next event that can show it.'] : []),
    ...(!shows('agent-start') ? ['No subagent start event takes context: delegated work gets no standards from Craft.'] : []),
    ...(!events['turn-end'] ? ['No turn-end event: no turn-end review.'] : []),
    ...hookControlLimits(platform)
  ];
}

// How the host treats a safety hook that fails or times out, whether a project can make it fail
// closed (`craft doctor --fail-closed` writes that switch), and how the host turns hooks off.
export function hookControl(platform) {
  const host = HOSTS[platform] ?? {};
  if (!host.events?.['before-tool']?.deny) return null;
  const { failure = { default: 'unknown', closed: null, evidence: 'unverified' }, hooksOff = null } = host;
  return { failure: failure.default, ...(failure.detail ? { detail: failure.detail } : {}), failClosed: failure.closed ?? null,
    failureEvidence: failure.evidence, hooksOff };
}

function hookControlLimits(platform) {
  const control = hookControl(platform);
  if (!control) return [];
  const failure = control.failClosed ? []
    : control.failure === 'mixed' ? [`A failed safety hook cannot be made to fail closed: ${control.detail}`]
    : control.failure === 'open' ? ['A safety hook that fails or times out lets the tool call run, and the host has no switch to make it fail closed.']
    : ['How the host treats a safety hook that fails or times out is not recorded, and no switch to make it fail closed is known.'];
  return [...failure, ...(control.hooksOff ? [`Hooks can be switched off: ${control.hooksOff.how} To tell: ${control.hooksOff.tell}`] : [])];
}

export function report(manifest, platform, skills, hookStatus, mcpStatus) {
  return {
    package: manifest.name, version: manifest.version, adapter: platform, sourceManifest: 'source-capability.json', skills,
    workflows: 'exported-as-skills', instructions: 'AGENTS.md-linked-from-skills',
    standards: 'included-on-demand', evals: 'included-not-executed', tools: 'included-not-executed',
    hooks: hookStatus, mcp: mcpStatus,
    hookMappings: manifest.hooks.map((definition) => ({ id: definition.name, normalizedEvent: definition.event, ...(hookMapping(platform, definition) ?? { supported: false }) })),
    runtime: `support/${packageExecutables(manifest)[0]}`,
    hookControl: hookControl(platform),
    executionControls: setupControls(platform).execution,
    featureSupport: featureSupport(platform),
    planningSupport: planningSupport(platform),
    sessionAdvice: sessionAdvice(platform, manifest),
    limitations: [...hookLimits(platform),
      ...(platform === 'agents' ? ['MCP declarations require host-specific registration.'] : []),
      ...(platform === 'codex' ? ['Hooks run only after the user approves them in Codex.'] : [])]
  };
}
