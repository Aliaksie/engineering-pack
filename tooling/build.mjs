#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { synchronizeVersion } from './version.mjs';
import { files, loadCapabilities, packageExecutables } from './lib/capabilities.mjs';
import { setupControls } from '../hosts/onboarding.mjs';
import { featureSupport, planningSupport } from '../hosts/capabilities.mjs';

import { copy, releaseSource, rewriteLinks, skillName, write, writeJson } from './export/export.mjs';
import { recordPackageFiles } from './export/package-files.mjs';
import * as claude from './export/claude/index.mjs';
import * as codex from './export/codex/index.mjs';
import * as agents from './export/agents/index.mjs';
import * as cursor from './export/cursor/index.mjs';
import * as copilot from './export/copilot/index.mjs';
import * as gemini from './export/gemini/index.mjs';
import * as geminiExtension from './export/gemini/extension.mjs';
import * as jetbrains from './export/jetbrains/index.mjs';
import * as antigravity from './export/antigravity/index.mjs';
import * as opencode from './export/opencode/index.mjs';

export const ADAPTERS = { claude, codex, cursor, copilot, gemini, agents, 'gemini-extension': geminiExtension, jetbrains, antigravity, opencode };
// Plugin hosts keep each package under `plugins/`; the others under `packages/`.
export const packageFolder = target => ['claude', 'antigravity'].includes(target) ? 'plugins' : 'packages';
// The file holding each package's instructions, where a host would load `AGENTS.md` unasked.
const instructionsFile = target => ADAPTERS[target].instructions ?? 'AGENTS.md';
const MARKER = '.capability-build.json';
// Exports a consumer merges into its own repository rather than installs as a unit.
const OVERLAYS = new Set(['cursor', 'copilot', 'gemini', 'jetbrains', 'agents']);

export function build(repo, target) {
  const version = synchronizeVersion(repo, undefined, true, { cargo: false });
  if (!Object.hasOwn(ADAPTERS, target)) throw new Error(`unknown adapter ${target}`);
  const packages = loadCapabilities(repo);
  const dist = path.join(repo, 'dist');
  if (fs.existsSync(dist) && fs.lstatSync(dist).isSymbolicLink()) throw new Error('dist must not be a symlink');
  fs.mkdirSync(dist, { recursive: true });
  const output = path.join(dist, target);
  if (fs.existsSync(output)) {
    if (fs.lstatSync(output).isSymbolicLink()) throw new Error('adapter output must not be a symlink');
    const marker = path.join(output, MARKER);
    if (fs.readdirSync(output).length && (!fs.existsSync(marker) || fs.lstatSync(marker).isSymbolicLink()
      || JSON.parse(fs.readFileSync(marker, 'utf8')).adapter !== target)) throw new Error(`refusing to replace unmanaged output: ${output}`);
  }
  const stage = fs.mkdtempSync(path.join(dist, `.${target}-`));
  try {
    const reports = packages.map((item) => ADAPTERS[target].emit(item, packages, stage, path.join(repo, 'hosts')));
    ADAPTERS[target].finish(packages, stage);
    for (const { manifest } of packages) {
      const destination = path.join(stage, packageFolder(target), manifest.name);
      const adapter = reports.find(entry => entry.package === manifest.name);
      // A package without `craft` has no hooks, status line or session to set up.
      if (!packageExecutables(manifest).includes('craft')) continue;
      fs.appendFileSync(path.join(destination, instructionsFile(target)), `\n${setupNotice(adapter.hooks, setupControls(target))}\n`);
      const setup = {
        formatVersion: 1, adapter: target, hooks: adapter.hooks, sessionAdvice: adapter.sessionAdvice,
        controls: setupControls(target), featureSupport: featureSupport(target),
        planningSupport: planningSupport(target)
      };
      writeJson(destination, 'SETUP.json', setup);
      // First-use notices need small adapter facts, not the full feature support matrix.
      const notice = { adapter: target, hooks: setup.hooks, sessionAdvice: setup.sessionAdvice,
        controls: { surface: setup.controls.surface, commands: setup.controls.commands } };
      const policy = fs.readFileSync(new URL('../packages/craft-engineering/standards/session-setup.md', import.meta.url), 'utf8');
      write(destination, 'SETUP.md', `${policy}\n## Export facts\n\n\`\`\`json\n${JSON.stringify(notice, null, 2)}\n\`\`\`\n`);
    }
    const license = path.join(repo, 'LICENSE');
    if (fs.existsSync(license)) {
      fs.copyFileSync(license, path.join(stage, 'LICENSE'));
      for (const { manifest } of packages) fs.copyFileSync(license, path.join(stage, packageFolder(target), manifest.name, 'LICENSE'));
    }
    // A project overlay merges into the consumer's repository: Craft's own docs and schemas
    // there would read as the project's documentation and decisions. Its links name the
    // release tag instead; a plugin or extension keeps them in its own folder.
    if (OVERLAYS.has(target)) {
      for (const file of files(stage).filter(file => file.endsWith('.md'))) {
        fs.writeFileSync(file, rewriteLinks(fs.readFileSync(file, 'utf8'), file, file, resolved => {
          const [top, ...rest] = path.relative(stage, resolved).split(path.sep);
          return ['docs', 'schemas'].includes(top) ? `${releaseSource(version)}/${[top, ...rest].map(encodeURIComponent).join('/')}` : resolved;
        }));
      }
    } else {
      copy(path.join(repo, 'docs'), path.join(stage, 'docs'));
      // Shared documentation can link into any package. Rebase those links to the
      // adapter's package folder and native skill names, just as package docs do.
      for (const source of files(path.join(repo, 'docs')).filter(file => file.endsWith('.md'))) {
        const targetFile = path.join(stage, path.relative(repo, source));
        const text = rewriteLinks(fs.readFileSync(source, 'utf8'), source, targetFile, resolved => {
          for (const item of packages) {
            const relative = path.relative(item.root, resolved);
            if (relative === '..' || relative.startsWith(`..${path.sep}`) || path.isAbsolute(relative)) continue;
            const parts = relative.split(path.sep);
            if (parts[0] === 'skills' && parts.length > 1) parts[1] = skillName(item.manifest.name, parts[1], target);
            if (relative === 'capability.json') parts[0] = 'source-capability.json';
            if (relative === 'AGENTS.md') parts[0] = instructionsFile(target);
            const destination = path.join(stage, packageFolder(target), item.manifest.name);
            // An export without Markdown workflows ships each one only as its skill.
            if (parts[0] === 'workflows' && parts.length === 2 && !fs.existsSync(path.join(destination, 'workflows'))) {
              return path.join(destination, 'skills', skillName(item.manifest.name, `workflow-${path.basename(parts[1], '.md')}`, target), 'SKILL.md');
            }
            return path.join(destination, ...parts);
          }
          return path.join(stage, path.relative(repo, resolved));
        });
        fs.writeFileSync(targetFile, text);
      }
      if (fs.existsSync(path.join(repo, 'schemas'))) copy(path.join(repo, 'schemas'), path.join(stage, 'schemas'));
    }
    for (const { manifest } of packages) recordPackageFiles(path.join(stage, packageFolder(target), manifest.name));
    write(stage, 'AGENTS.md', `# AI Capability Packages\n\nRead the target repository's own instructions before using these optional capabilities.\n\n${reports.map((entry) => `- ${entry.package}: ${packageFolder(target)}/${entry.package}/${instructionsFile(target)}`).join('\n')}\n\nSee adapter-report.json for feature support and limitations.\n`);
    writeJson(stage, 'adapter-report.json', { formatVersion: 1, version, adapter: target, packages: reports });
    writeJson(stage, MARKER, { formatVersion: 1, version, adapter: target });
    fs.rmSync(output, { recursive: true, force: true });
    fs.renameSync(stage, output);
    return reports;
  } catch (error) {
    fs.rmSync(stage, { recursive: true, force: true });
    throw error;
  }
}

// The first-use notice carries its own facts so ordinary work never needs SETUP.md;
// that page serves the explicit setup check and setup or usage questions.
export function setupNotice(hooks, controls) {
  const hookFact = hooks.startsWith('unsupported')
    ? 'this export registers no automatic hooks'
    : `this export declares automatic hooks (\`${hooks}\`), but installation does not prove they run`;
  const commands = Object.entries(controls.commands).map(([use, command]) => `\`${command}\` (${use})`);
  const controlFact = commands.length ? ` Native controls (${controls.surface}): ${commands.join(', ')}.` : '';
  return 'On first use in a conversation, give one brief setup notice for all Craft packages alongside the work: '
    + `${hookFact}.${controlFact} Users can ask "Check Craft Capabilities setup, hook activity and session usage." `
    + 'Read [setup and session visibility](SETUP.md) only for that check or a setup, hook or usage question, not for ordinary work. '
    + 'A lookup needs no notice.';
}

// Check generated exports without re-running a model or contacting a service.
export function checkBuild(repo, target) {
  const directory = path.join(repo, 'dist', target);
  const reportFile = path.join(directory, 'adapter-report.json');
  if (!fs.existsSync(reportFile)) return [`missing ${target} export; run npm run build`];
  const report = JSON.parse(fs.readFileSync(reportFile, 'utf8'));
  const packages = loadCapabilities(repo);
  const errors = [];
  for (const { manifest } of packages) {
    const entry = report.packages.find((entry) => entry.package === manifest.name);
    if (!entry || entry.version !== manifest.version) errors.push(`${target}: stale or missing ${manifest.name}`);
    const base = path.join(directory, packageFolder(target), manifest.name);
    if (!fs.existsSync(path.join(base, instructionsFile(target)))) errors.push(`${target}: missing package instructions`);
  }
  files(directory); // Reject symlinks in the export too.
  return errors;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  const args = process.argv.slice(2);
  const target = args.length ? args[0] : 'all';
  if (args.length > 1 || (target !== 'all' && !Object.hasOwn(ADAPTERS, target))) {
    process.stderr.write('usage: node tooling/build.mjs [all|claude|codex|cursor|copilot|gemini|agents|gemini-extension|jetbrains|antigravity|opencode]\n');
    process.exitCode = 2;
  } else {
    const repo = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
    try {
      for (const name of target === 'all' ? Object.keys(ADAPTERS) : [target]) {
        const reports = build(repo, name);
        process.stdout.write(`${name}: exported ${reports.length} capability packages to dist/${name}\n`);
      }
    } catch (error) { process.stderr.write(`${error.message}\n`); process.exitCode = 1; }
  }
}
