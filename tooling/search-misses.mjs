#!/usr/bin/env node
// Which searches from real sessions Craft's after-search hook answers, and what kinds the rest
// are. Reads Claude Code transcripts and Codex rollouts (a rollout started outside `--root` is
// skipped whole), folds identical searches, asks the native binary how its
// hook reads each command (`search-read`), and with `--replay` runs each through the real hook
// in a throwaway clone of `--root`, one fresh session per search, so the user's Craft state is
// never touched. Searches are replayed against the clone's tree, not the tree each session saw.
// Read-only for the project; it calls no model. Output: counts per kind and reason, and with
// `--out` the classified searches, which hold the sessions' own patterns: keep that file private.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { SEARCH } from './session-audit.mjs';
import { nativeBinary } from './lib/native-binary.mjs';

// What a search the hook did not answer was looking for. `name`, `common-name`, `meaning`,
// `cross-file` and `docs` are the kinds a better answer could target; the rest are limits of
// form or scope.
export const KINDS = {
  answered: 'answered from the index',
  name: 'one code name or its declaration, no complete answer',
  gone: 'a code name no file of the replayed tree holds any more',
  'common-name': 'one code name, more matches than an answer holds',
  'several-names': 'several code names in one pattern',
  outline: 'declarations of a kind: every `pub fn`, `^class`',
  'cross-file': 'a relation between files: imports, uses',
  text: 'a string, key, flag or message, not a code name',
  meaning: 'words or a phrase',
  docs: 'documentation, read as text',
  'output-filter': "another command's output, not the project",
  form: 'a command form the hook does not read',
  'other-checkout': 'another checkout or folder',
  'file-search': 'a file-name search, not a content search',
  'replay-limit': 'an outcome of the replay itself',
  unreplayed: 'a code name not replayed',
};

const IDENT = '[A-Za-z_$][A-Za-z0-9_$]*';
const QUALIFIED = new RegExp(`^${IDENT}(?:(?:\\.|::)${IDENT})*$`);
const KEYWORD = '(?:pub(?:\\\\?\\((?:crate|super)\\\\?\\))?\\s+|export\\s+|async\\s+|static\\s+|public\\s+|private\\s+|protected\\s+)*(?:fn|struct|enum|trait|impl|mod|class|interface|record|def|function|const|let|var|type)';
const KEYWORDS = /^(?:pub|fn|struct|enum|trait|impl|mod|class|interface|record|def|function|const|let|var|type|export|import|use|require|from|include)$/;
const FILE = /\.(?:json|ya?ml|toml|md|rs|m?[jt]sx?|java|py|go|sh|lock|txt|html|css|scm)$/;
const SPACE = '(?:\\\\s[+*]?|\\s+|\\[\\[:space:\\]\\][+*]?)';
// A declaration of one name, and a declaration of any name of a kind.
const DECLARES = new RegExp(`^${KEYWORD}${SPACE}+(?:\\\\b)?${IDENT}(?:(?:\\.|::)${IDENT})*$`);
const OUTLINE = new RegExp(`^${KEYWORD}(?:${SPACE}|$)`);
const IMPORTS = /^(?:import|require|use|from|include|mod|extern crate)\b|^@import\b|\bimport\(|\brequire\(/;

/// The alternatives of a pattern, `\|` in grep's basic syntax or `|` otherwise, each without
/// anchors, word bounds, a call's parenthesis or a group around the whole.
export function alternatives(pattern, literal = false) {
  if (literal) return [pattern];
  const body = pattern.replace(/^\((?:\?:)?(.*)\)$/, '$1');
  return body.split(/\\\||(?<!\\)\|/).map(part => part
    .replace(/^\^/, '').replace(/^(?:\\[sb]\*?|\s)+/, '').replace(/(?:\\b|\$)+$/, '')
    .replace(/(?:\\?\(|\\b|\\s\*|\\s\+)+$/, '').trim()).filter(Boolean);
}

/// What one alternative looks for.
function part(text) {
  const plain = text.replaceAll('\\.', '.');
  if (/^(?:import|use|require|from|include|mod)$/.test(plain)) return 'cross-file';
  if (KEYWORDS.test(plain)) return 'outline';
  if (FILE.test(plain)) return 'text';
  if (QUALIFIED.test(plain)) return 'name';
  if (IMPORTS.test(text)) return 'cross-file';
  if (DECLARES.test(text)) return 'name';
  if (OUTLINE.test(text)) return 'outline';
  if (/["'`]|^-|[:=]|\\\[|\[\^|\{\d/.test(text)) return 'text';
  if (/[A-Za-z]{2,}\s+[A-Za-z]{2,}/.test(text)) return 'meaning';
  return 'text';
}

/// What a pattern that names no single code name looks for.
export function shape(pattern, literal = false) {
  const kinds = alternatives(pattern, literal).map(part);
  if (!kinds.length) return 'text';
  if (kinds.every(kind => kind === 'name')) return kinds.length > 1 ? 'several-names' : 'name';
  for (const kind of ['cross-file', 'outline', 'meaning']) if (kinds.includes(kind)) return kind;
  return 'text';
}

/// Whether a searched place is documentation: a Markdown or text file, or a docs folder.
export function documentation(place) {
  return /\.(?:md|markdown|mdx|rst|adoc|txt)$/i.test(place) || /(?:^|\/)(?:docs?|documentation)(?:\/|$)/i.test(place)
    || /(?:^|\/)(?:README|CHANGELOG|AGENTS|CLAUDE|SKILL)(?:\.[a-z]+)?$/i.test(place);
}

/// Whether an absolute path lies outside `root`: above it, or on another Windows drive, where
/// the relative path is itself absolute.
function away(root, place) {
  const relative = path.relative(root, place);
  return relative.startsWith('..') || path.isAbsolute(relative);
}

/// Whether a searched place lies outside the folder the search ran in and its checkout:
/// an absolute path not under `root`, or a path that climbs out of it.
export function outside(place, folder, root) {
  if (path.isAbsolute(place)) return away(root, place);
  return path.posix.normalize(path.posix.join(folder ?? '', place)).startsWith('..');
}

/// The kind of one search from how the hook reads its command and, when replayed, what the
/// hook recorded: `{answered}` or `{skipped, withheld?}`. `away` marks a search of a place
/// outside the checkout.
export function classify(reading, outcome, away = false) {
  if (reading.search === 'none') return { kind: 'file-search', reason: 'none' };
  if (outcome?.answered) return { kind: 'answered', reason: 'answered' };
  const reason = outcome?.skipped ?? reading.reason ?? (reading.search === 'name' ? 'unreplayed' : 'unknown');
  const withheld = outcome?.withheld;
  const why = withheld ? `${reason}:${withheld}` : reason;
  if (outcome?.gone) return { kind: 'gone', reason: why };
  if (reason === 'other-checkout' || away) return { kind: 'other-checkout', reason };
  if (reason === 'not-code') return { kind: 'output-filter', reason };
  if (reason === 'unsupported-form') return { kind: 'form', reason };
  // A search that reads only documents looks for text, whatever its pattern.
  if (reading.places?.length && reading.places.every(documentation)) return { kind: 'docs', reason: why };
  switch (reason) {
    case 'unreplayed': return { kind: 'unreplayed', reason };
    case 'repeated': case 'answer-budget': case 'context-taken': case 'index-not-ready': case 'over-time': case 'failed':
      return { kind: 'replay-limit', reason };
    case 'withheld':
      return { kind: ['too-many-rows', 'over-budget'].includes(withheld) ? 'common-name' : 'name', reason: why };
    case 'not-identifier': return { kind: shape(reading.pattern ?? '', reading.literal), reason };
    default: return { kind: 'name', reason };
  }
}

/// The searches one command line runs, each with its own reading: the line itself, or each
/// search of a line that runs several (`several: true`), which the hook answers none of.
export function searchesOf(reading) {
  return reading.searches?.length > 1 ? reading.searches.map(one => ({ reading: one, several: true })) : [{ reading, several: false }];
}

/// A command that runs one search the way a line of several ran it, for replaying it alone.
export function alone(reading) {
  const quote = text => `'${text.replaceAll("'", `'\\''`)}'`;
  return ['rg', '-n', ...(reading.literal ? ['-F'] : []), '-e', quote(reading.pattern), ...(reading.places ?? []).map(quote)].join(' ');
}

const lines = file => fs.readFileSync(file, 'utf8').split('\n').flatMap(line => {
  try { return line.trim() ? [JSON.parse(line)] : []; } catch { return []; }
});
const transcripts = place => fs.statSync(place).isDirectory()
  ? fs.readdirSync(place, { withFileTypes: true }).flatMap(entry => transcripts(path.join(place, entry.name)))
  : place.endsWith('.jsonl') ? [place] : [];

/// The string literals of JavaScript source, decoded: `"…"`, `'…'` and template literals
/// without a `${…}` substitution, whose text is only known when the code runs.
export function literals(source) {
  const found = [];
  for (let at = 0; at < source.length; at += 1) {
    const quote = source[at];
    if (quote === '/' && source[at + 1] === '/') { at = source.indexOf('\n', at); if (at < 0) break; continue; }
    if (!`"'\``.includes(quote)) continue;
    let text = '', dynamic = false, end = at + 1;
    for (; end < source.length && source[end] !== quote; end += 1) {
      const c = source[end];
      if (c === '\\') {
        const next = source[end += 1];
        text += { n: '\n', t: '\t', r: '\r', 0: '\0' }[next] ?? next;
      } else {
        if (quote === '`' && c === '$' && source[end + 1] === '{') dynamic = true;
        text += c;
      }
    }
    if (!dynamic) found.push(text);
    at = end;
  }
  return found;
}

// The last words an assistant said before a call, for telling what a search was for.
const said = text => text.replace(/\s+/g, ' ').trim().slice(-400);

/// Every shell search in Claude Code transcripts and Codex rollouts, with the folder it ran in
/// relative to `root` (`null` outside it), the host, and what the assistant said last before
/// it, folded by folder and command: `[{folder, command, count, host, context}]`. A Codex
/// search is a command string its `exec` tool code passes to `exec_command`; every search is
/// replayed as Claude's shell tool would run it, which the hook reads the same way.
export function extract(files, root) {
  const found = new Map();
  const add = (cwd, command, host, context) => {
    if (typeof command !== 'string' || !SEARCH.test(command)) return;
    const relative = cwd ? path.relative(root, cwd) : null;
    const folder = relative === null || relative.startsWith('..') || path.isAbsolute(relative) ? null : relative.split(path.sep).join('/');
    const key = `${folder}\0${command}`;
    const entry = found.get(key) ?? { folder, command, count: 0, host, context };
    entry.count += 1;
    found.set(key, entry);
  };
  for (const file of files) {
    let cwd = null, context = '';
    for (const record of lines(file)) {
      const payload = record.payload;
      // A Codex session of another project is none of this checkout's.
      if (record.type === 'session_meta' && payload?.cwd && away(root, payload.cwd)) break;
      if (record.type === 'assistant' && Array.isArray(record.message?.content)) {
        for (const block of record.message.content) {
          if (block.type === 'text' || block.type === 'thinking') context = said(block.text ?? block.thinking ?? '') || context;
          if (block.type === 'tool_use' && block.name === 'Bash') add(record.cwd, block.input?.command, 'claude', context);
        }
      } else if (record.type === 'session_meta' || record.type === 'turn_context') {
        cwd = payload?.cwd ?? cwd;
      } else if (payload?.type === 'message' && payload.role === 'assistant') {
        context = said((payload.content ?? []).map(part => part.text ?? '').join(' ')) || context;
      } else if (payload?.type === 'reasoning') {
        context = said((payload.summary ?? []).map(part => part.text ?? '').join(' ')) || context;
      } else if (payload?.type === 'custom_tool_call' && payload.name === 'exec' && typeof payload.input === 'string') {
        for (const command of literals(payload.input)) add(cwd, command, 'codex', context);
      }
    }
  }
  return [...found.values()];
}

// How the hook reads each command, in batches that fit the binary's 64 KiB input bound. A
// command too long for one input on its own is counted as a form the hook does not read.
const INPUT = 60_000;
function readings(binary, commands) {
  const directory = fs.mkdtempSync(path.join(os.tmpdir(), 'craft-misses-'));
  const file = path.join(directory, 'commands.json');
  const read = new Array(commands.length);
  const flush = batch => {
    if (!batch.length) return;
    fs.writeFileSync(file, JSON.stringify(batch.map(i => commands[i])));
    const child = spawnSync(binary, ['search-read', '--data', file, '--json'], { encoding: 'utf8', maxBuffer: 1 << 28 });
    if (child.status !== 0) throw new Error(`search-read: ${child.stderr}`);
    JSON.parse(child.stdout).forEach((reading, k) => { read[batch[k]] = reading; });
  };
  try {
    let batch = [], bytes = 2;
    commands.forEach((command, i) => {
      const size = Buffer.byteLength(JSON.stringify(command)) + 1;
      if (size > INPUT) { read[i] = { search: 'skipped', reason: 'unsupported-form', oversized: true }; return; }
      if (bytes + size > INPUT) { flush(batch); batch = []; bytes = 2; }
      batch.push(i);
      bytes += size;
    });
    flush(batch);
  } finally { fs.rmSync(directory, { recursive: true, force: true }); }
  return read;
}

/// A clone of `root`'s committed tree with its index built, and the hook replay over it.
function replayer(binary, root) {
  const work = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-misses-replay-')));
  const clone = path.join(work, 'checkout'), home = path.join(work, 'home');
  fs.mkdirSync(home);
  const cloned = spawnSync('git', ['clone', '-q', '--no-hardlinks', root, clone], { encoding: 'utf8' });
  if (cloned.status !== 0) throw new Error(`clone: ${cloned.stderr}`);
  fs.mkdirSync(path.join(clone, '.craft'), { recursive: true });
  if (!fs.existsSync(path.join(clone, '.craft/project.json'))) fs.writeFileSync(path.join(clone, '.craft/project.json'), '{"formatVersion":1}\n');
  const env = { ...process.env, HOME: home, USERPROFILE: home, CLAUDE_PROJECT_DIR: clone, CRAFT_EVIDENCE_WARM: '0' };
  // Build the whole index first, so no replayed search waits on indexing.
  for (let round = 0; round < 200; round += 1) {
    const refresh = spawnSync(binary, ['project-evidence', 'refresh', '--enable', '--root', clone, '--max-duration-ms', '60000', '--json'], { encoding: 'utf8', env });
    if (refresh.status !== 0) throw new Error(`refresh: ${refresh.stderr}`);
    if (!JSON.parse(refresh.stdout).deferred) break;
  }
  const sessions = path.join(clone, '.craft/state/sessions');
  let next = 0;
  return {
    clone,
    replay(folder, command, name) {
      next += 1;
      const cwd = path.join(clone, folder ?? '');
      const input = { session_id: `misses-${next}`, cwd: fs.existsSync(cwd) ? cwd : clone, hook_event_name: 'PostToolUse',
        tool_name: 'Bash', tool_input: { command: command.split(root).join(clone) }, tool_response: { stdout: '', stderr: '' }, tool_use_id: `toolu_misses_${next}` };
      spawnSync(binary, ['hook', 'claude', 'after-tool', '--package', 'craft-delivery', '--handler', 'deliver', '--scope', 'any'],
        { cwd: clone, input: JSON.stringify(input), encoding: 'utf8', env, timeout: 30000 });
      const records = fs.existsSync(sessions) ? fs.readdirSync(sessions).map(dir => path.join(sessions, dir, 'delivered.json')).filter(fs.existsSync) : [];
      const searches = records.length === 1 ? JSON.parse(fs.readFileSync(records[0], 'utf8')).searches ?? {} : {};
      fs.rmSync(sessions, { recursive: true, force: true });
      if (searches.answered) return { answered: true };
      const skipped = Object.entries(searches.skipped ?? {}).find(([, n]) => n > 0)?.[0];
      const withheld = Object.entries(searches.withheld ?? {}).find(([, n]) => n > 0)?.[0];
      if (!skipped) return { skipped: 'failed' };
      // A name no file holds any more was renamed or removed since the session searched it.
      const word = name.split(/\.|::/).pop();
      const gone = withheld === 'no-rows' && spawnSync('git', ['grep', '-q', '-w', '-F', '-e', word], { cwd: clone }).status === 1;
      return { skipped, withheld, gone };
    },
    close() { fs.rmSync(work, { recursive: true, force: true }); },
  };
}

/// Counts per kind and reason, by distinct search and by every time it ran.
export function summarize(classified) {
  const kinds = {}, reasons = {};
  for (const { kind, reason, count, several } of classified) {
    kinds[kind] ??= { searches: 0, runs: 0, several: 0 };
    kinds[kind].searches += 1;
    kinds[kind].runs += count;
    if (several) kinds[kind].several += count;
    reasons[`${kind} ${reason}`] = (reasons[`${kind} ${reason}`] ?? 0) + count;
  }
  const hosts = {};
  for (const { host, count } of classified) if (host) hosts[host] = (hosts[host] ?? 0) + count;
  return { searches: classified.length, runs: classified.reduce((total, c) => total + c.count, 0), hosts,
    severalLines: new Set(classified.filter(c => c.several).map(c => `${c.folder}\0${c.command}`)).size, kinds, reasons };
}

function table(summary) {
  const rows = Object.entries(summary.kinds).sort((a, b) => b[1].runs - a[1].runs)
    .map(([kind, { searches, runs, several }]) => `${kind.padEnd(15)} ${String(runs).padStart(7)} ${String(searches).padStart(8)} ${String(several).padStart(8)}  ${KINDS[kind] ?? ''}`);
  const reasons = Object.entries(summary.reasons).sort((a, b) => b[1] - a[1]).map(([reason, runs]) => `  ${reason.padEnd(40)} ${runs}`);
  return [`${summary.runs} searches run (${Object.entries(summary.hosts).map(([host, n]) => `${host} ${n}`).join(', ')}), ${summary.searches} distinct; ${summary.severalLines} command lines ran several searches, which the hook answers none of`,
    `${'kind'.padEnd(15)} ${'runs'.padStart(7)} ${'distinct'.padStart(8)} ${'several'.padStart(8)}`, ...rows, 'by reason (runs):', ...reasons].join('\n') + '\n';
}

function main(args) {
  const value = name => { const at = args.indexOf(name); return at >= 0 ? args[at + 1] : undefined; };
  const root = path.resolve(value('--root') ?? process.cwd());
  const places = args.filter((arg, i) => !arg.startsWith('--') && !['--root', '--binary', '--out', '--limit'].includes(args[i - 1]));
  if (!places.length) {
    process.stderr.write('usage: search-misses <transcripts...> [--root checkout] [--replay] [--limit n] [--out file.json] [--binary craft] [--json]\n');
    return 2;
  }
  const binary = value('--binary') ?? nativeBinary();
  const checkout = fs.realpathSync.native(root);
  let searches = extract(places.flatMap(transcripts), checkout);
  // A search run outside the checkout cannot be replayed against it.
  const elsewhere = searches.filter(s => s.folder === null);
  searches = searches.filter(s => s.folder !== null);
  const limit = Number(value('--limit') ?? 0);
  if (limit > 0) searches = searches.sort((a, b) => b.count - a.count).slice(0, limit);
  const read = readings(binary, searches.map(s => s.command));
  const hook = args.includes('--replay') ? replayer(binary, root) : null;
  const classified = [];
  try {
    searches.forEach((search, i) => {
      for (const { reading, several } of searchesOf(read[i])) {
        const command = several ? (reading.search === 'name' ? alone(reading) : null) : search.command;
        const away = (reading.places ?? []).some(place => outside(place, search.folder, checkout));
        // Only a code name can get an answer; every other search's outcome is its reading.
        const outcome = hook && command && reading.search === 'name' && !away ? hook.replay(search.folder, command, reading.name) : null;
        classified.push({ ...search, several, reading, outcome, ...classify(reading, outcome, away) });
      }
    });
  } finally { hook?.close(); }
  for (const search of elsewhere) classified.push({ ...search, kind: 'other-checkout', reason: 'outside-root' });
  const summary = summarize(classified);
  if (value('--out')) fs.writeFileSync(value('--out'), JSON.stringify({ root, replayed: Boolean(hook), summary, searches: classified }, null, 1) + '\n');
  process.stdout.write(args.includes('--json') ? JSON.stringify(summary) + '\n' : table(summary));
  return 0;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) process.exitCode = main(process.argv.slice(2));
