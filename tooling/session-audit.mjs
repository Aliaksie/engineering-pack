#!/usr/bin/env node
// One real session's engagement card: what Craft recorded for it, joined with what the host
// transcript shows the agent did. Read-only; it does not call a model or change Craft state.
// Transcript formats belong to each host and change between versions, so transcript counts
// are best-effort and a value the transcript does not carry stays unknown (null).
import fs from 'node:fs';
import path from 'node:path';
import { createHmac } from 'node:crypto';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { nativeBinary } from './lib/native-binary.mjs';
import { repeatedAfterCompaction } from './lib/session-actions.mjs';
import { onlyReads, trace, traceMarkdown, turn } from './lib/workflow-trace.mjs';

export const SEARCH = /(?:^|[\s;&|(])(?:rg|grep|egrep|find|fd|ag|ack)\s|git\s+grep\s/;
const SCRIPTS = new Set(['locate', 'route', 'session', 'context:report', 'telemetry:report']);
// Words that run the next word as the command, and options of theirs that take no value.
const WRAPPERS = new Set(['env', 'command', 'exec', 'time', 'nohup']);
// Tools of each host that write files, and the ones that put a question to the user.
const EDITS = new Set(['Edit', 'MultiEdit', 'Write', 'NotebookEdit', 'apply_patch']);
const QUESTIONS = new Set(['AskUserQuestion', 'request_user_input']);
const LOOKUPS = new Set(['locate', 'question', 'route']);
// Thresholds for the signals; they flag a session for a closer look, they do not grade it.
const MANY_SEARCHES = 5, MANY_REREADS = 3, SLOW_HOOK_MS = 1000, START_SLACK_MS = 60000;

const lines = file => fs.readFileSync(file, 'utf8').split('\n').flatMap(line => {
  try { return line.trim() ? [JSON.parse(line)] : []; } catch { return []; }
});
const increment = (counts, key, by = 1) => { counts[key] = (counts[key] ?? 0) + by; return counts; };

// Tools that write no project file. Any other one, a subagent or an MCP tool included, may have.
const READING = new Set(['Read', 'Grep', 'Glob', 'LS', 'ToolSearch', 'WebSearch', 'WebFetch', 'Skill', 'ListAgents', 'TaskList', 'TaskGet',
  'view_image', 'update_plan', 'list_agents', 'list_agent_models', 'web__run', 'text', ...QUESTIONS]);
const SHELLS = new Set(['Bash', 'shell', 'local_shell', 'exec_command', 'shell_command']);
// Records the host writes as the user: a finished task, a local command, an interruption.
const HOST_TEXT = /^\s*(?:<(?:task-notification|command-name|command-message|local-command-\w+|bash-\w+|system-reminder)>|\[Request interrupted)/;

// How Claude Code words a refusal it did not mark; a command that ran and failed starts with its exit code.
const REFUSED = /^(?:Error: )?(?:Permission to use \S+ has been denied|PreToolUse:\S+ hook error)/;

// What a tool call adds to its turn; a file a shell command writes is not counted as an edit.
function used(current, name, ran = []) {
  if (!current) return;
  if (EDITS.has(name)) current.edits++;
  else if (QUESTIONS.has(name)) current.questions++;
  else if (SHELLS.has(name) ? !ran.length : !READING.has(name)) current.opaque++;
  current.commands.push(...ran);
}

// A call that failed changed no file as far as the transcript says, which is not proof.
function undone(current, edits = 1) {
  if (!current) return;
  current.edits -= edits;
  current.opaque++;
}

// The shell commands in a code-mode call, which embeds them as `cmd:"..."` literals of any
// quote; `whole` is false when the text of one is not all there.
function embedded(input) {
  const found = [...input.matchAll(/\bcmd["']?\s*:\s*("(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|`(?:[^`\\]|\\.)*`)(\s*(?:[,})]|$))?/gs)];
  // An expression continues past its first literal: `"cat a" + target`.
  const ended = found.every(([, , end]) => end !== undefined);
  const plain = literal => literal.slice(1, -1).replace(/\\(.)/gs, (_, c) => ({ n: '\n', t: '\t', r: '\r' })[c] ?? c);
  const commands = found.map(([, literal]) => { try { return JSON.parse(literal); } catch { return plain(literal); } });
  const calls = [...input.matchAll(/\btools\.(\w+)/g)].map(([, name]) => name);
  const shells = calls.filter(name => SHELLS.has(name)).length;
  const whole = ended && shells === commands.length && !found.some(([, literal]) => literal[0] === '`' && literal.includes('${'));
  return { commands, calls, whole };
}

// The actions of one shell command: what it reads or looks up, then the command itself.
function looked(text, root) {
  const found = [];
  for (const words of onlyReads(text) ? simpleCommands(text) : []) {
    const [name, ...args] = words, command = words.join(' ');
    // At the end of a pipe these name no file; the script of `sed` is not one either.
    const files = args.filter(arg => !/^-|^\d+$/.test(arg)).length - (name === 'sed' ? 1 : 0);
    if (name === 'cat' && args.length && !args.some(arg => arg.startsWith('-'))) found.push(...args.map(file => ({ kind: 'read', key: path.resolve(root ?? '.', file) })));
    else if (['cat', 'sed', 'head', 'tail', 'nl'].includes(name)) { if (files > 0) found.push({ kind: 'read', key: command }); }
    else if (SEARCH.test(`${command} `) || LOOKUPS.has(craftCommand(words))) found.push({ kind: 'lookup', key: command });
  }
  return [...found, { kind: 'command', text }];
}

function claude(records) {
  const session = records.find(r => r.sessionId)?.sessionId, root = records.find(r => r.cwd)?.cwd;
  const tools = {}, commands = [], reads = [], skills = [], usage = new Map();
  const turns = [], edited = new Map(), actions = [];
  // Calls the host or a hook refused: the agent tried them, and nothing ran.
  const refused = new Set(records.flatMap(({ toolDenialKind, message }) => !Array.isArray(message?.content) ? []
    : message.content.filter(c => c.type === 'tool_result' && c.is_error && (toolDenialKind || REFUSED.test([c.content].flat().map(part => part?.text ?? part).join('\n')))).map(c => c.tool_use_id)));
  let prompts = 0;
  for (const record of records) {
    const hook = record.attachment;
    if (hook?.type === 'hook_additional_context' && hook.hookEvent === 'UserPromptSubmit') turns.at(-1)?.context.push([hook.content].flat().join('\n'));
    const content = Array.isArray(record.message?.content) ? record.message.content : [];
    if (record.subtype === 'compact_boundary') {
      actions.push({ kind: 'compaction' });
      if (turns.length) turns.at(-1).compacted = true;
    }
    const typed = typeof record.message?.content === 'string' ? record.message.content : content.find(c => c.type === 'text')?.text;
    if (record.type === 'user' && !record.isMeta && !record.isCompactSummary && typed !== undefined) {
      // What follows a record of the host is not the previous request's work.
      const asked = (record.origin?.kind ?? 'human') === 'human' && !HOST_TEXT.test(typed);
      if (asked) prompts++;
      turns.push(turn(asked));
    }
    for (const result of record.type === 'user' ? content.filter(c => c.type === 'tool_result' && c.is_error) : []) {
      const failed = edited.get(result.tool_use_id);
      undone(failed?.at);
      if (failed) failed.action.failed = true;
      edited.delete(result.tool_use_id);
    }
    if (record.type !== 'assistant') continue;
    // Each content block repeats its message's usage; count every model call once.
    if (record.message?.id && record.message.usage) usage.set(record.message.id, record.message.usage);
    for (const { text } of content.filter(c => c.type === 'text')) turns.at(-1)?.answer.push(text);
    for (const call of content.filter(c => c.type === 'tool_use')) {
      increment(tools, call.name);
      if (refused.has(call.id)) continue;
      used(turns.at(-1), call.name, call.name === 'Bash' && call.input?.command ? [call.input.command] : []);
      const input = call.input ?? {};
      if (EDITS.has(call.name)) {
        const action = { kind: 'edit' };
        actions.push(action);
        if (call.id) edited.set(call.id, { at: turns.at(-1), action });
      } else if (call.name === 'Read' && input.file_path) {
        // Another part of a file is not the same read.
        actions.push({ kind: 'read', key: [path.resolve(root ?? '.', input.file_path), input.offset, input.limit].filter(part => part !== undefined).join(':') });
      } else if (call.name === 'Grep' || call.name === 'Glob') actions.push({ kind: 'lookup', key: `${call.name} ${JSON.stringify(input)}` });
      else if (call.name === 'Bash' && input.command) actions.push(...looked(input.command, root));
      else if (!READING.has(call.name)) actions.push({ kind: 'other' });
      if (call.name === 'Bash' && call.input?.command) commands.push(call.input.command);
      if (call.name === 'Read' && call.input?.file_path) reads.push(call.input.file_path);
      if (call.name === 'Skill' && call.input?.skill) skills.push(call.input.skill);
    }
  }
  const sum = key => [...usage.values()].reduce((total, u) => total + (u[key] ?? 0), 0);
  return { host: 'claude', session, root, prompts, turns, tools, commands, reads, skills, actions, modelCalls: usage.size,
    tokens: { input: sum('input_tokens') + sum('cache_creation_input_tokens'), cached: sum('cache_read_input_tokens'), output: sum('output_tokens') },
    window: window(records.map(r => r.timestamp)) };
}

function codex(records) {
  const meta = records.find(r => r.type === 'session_meta')?.payload ?? {};
  const tools = {}, commands = [], turns = [], patched = new Map(), actions = [];
  const acted = (name, ran = []) => actions.push(...EDITS.has(name) ? [{ kind: 'edit' }]
    : ran.length ? ran.flatMap(text => looked(text, meta.cwd)) : READING.has(name) ? [] : [{ kind: 'other' }]);
  let prompts = 0, total = null, answering = false;
  for (const { type, payload = {} } of records) {
    // One turn starts per user prompt; injected instructions arrive as user messages too.
    if (type === 'event_msg' && payload.type === 'task_started') { prompts++; answering = false; turns.push(turn()); }
    if (type === 'compacted') {
      actions.push({ kind: 'compaction' });
      if (turns.length) turns.at(-1).compacted = true;
    }
    if (type === 'event_msg' && payload.type === 'token_count' && payload.info?.total_token_usage) total = payload.info.total_token_usage;
    if (type !== 'response_item') continue;
    if (payload.type === 'message') {
      const text = (payload.content ?? []).map(part => part.text ?? '').join('\n');
      // Context added once the model works belongs to a tool call, not to the request.
      if (payload.role === 'developer' && !answering) turns.at(-1)?.context.push(text);
      if (payload.role === 'assistant') turns.at(-1)?.answer.push(text);
    }
    if (payload.role === 'assistant' || payload.name) answering = true;
    // A request typed while the model works brings its own hint.
    if (payload.role === 'user') answering = false;
    const before = turns.at(-1)?.edits;
    if (payload.type === 'function_call') {
      increment(tools, payload.name);
      try {
        const { cmd, command } = JSON.parse(payload.arguments);
        const text = cmd ?? command;
        const ran = text ? [Array.isArray(text) ? text.join(' ') : text] : [];
        commands.push(...ran);
        used(turns.at(-1), payload.name, ran);
        acted(payload.name, ran);
      } catch { used(turns.at(-1), 'unreadable'); acted('unreadable'); }
    }
    if (payload.type === 'custom_tool_call') {
      increment(tools, payload.name);
      const { commands: ran, calls, whole } = embedded(String(payload.input));
      const first = actions.length;
      commands.push(...ran);
      if (payload.name === 'apply_patch') acted('apply_patch');
      else {
        for (const name of calls.filter(name => !SHELLS.has(name))) acted(name);
        if (ran.length) acted('shell', ran);
        // A script that also edits, or cannot be read whole, does not show the order of its calls.
        if (!calls.length || !whole || (ran.length && calls.some(name => EDITS.has(name)))) acted('unreadable');
      }
      if (payload.name === 'apply_patch') used(turns.at(-1), 'apply_patch');
      else if (!calls.length) used(turns.at(-1), 'unreadable');
      else {
        for (const name of calls.filter(name => !SHELLS.has(name))) used(turns.at(-1), name);
        if (!whole) used(turns.at(-1), 'unreadable');
        turns.at(-1)?.commands.push(...ran);
      }
      const edits = turns.length ? turns.at(-1).edits - before : 0;
      if (edits) patched.set(payload.call_id, { at: turns.at(-1), edits, made: actions.slice(first).filter(action => action.kind === 'edit') });
    }
    // The exit code of a command in the same script says nothing about the patch.
    const patch = payload.type === 'custom_tool_call_output' && patched.get(payload.call_id);
    if (patch && /^Script failed|verification failed|patch rejected/im.test([payload.output].flat().map(part => part?.text ?? part).join('\n'))) {
      undone(patch.at, patch.edits);
      for (const action of patch.made) action.failed = true;
    }
  }
  return { host: 'codex', session: meta.id, root: meta.cwd, prompts, turns, tools, commands, reads: null, skills: null, actions, modelCalls: null,
    tokens: total && { input: total.input_tokens - (total.cached_input_tokens ?? 0), cached: total.cached_input_tokens ?? null, output: total.output_tokens },
    window: window(records.map(r => r.timestamp)) };
}

// The common rows of `lib/host-records.mjs`: Copilot, OpenCode and Antigravity.
function hosted(records) {
  const { host, id: session, cwd: root, contextSeen } = records.find(r => r.type === 'host_session');
  const tools = {}, commands = [], reads = [], skills = [], turns = [], actions = [], usage = records.filter(r => r.type === 'usage');
  const named = { shell: 'Bash', edit: 'Edit', read: 'Read', lookup: 'Grep', skill: 'Skill', quiet: 'text' };
  for (const { type, text, name, kind, input, command, path: file, failed } of records) {
    const current = turns.at(-1);
    if (type === 'request') turns.push(turn());
    else if (type === 'context') current?.context.push(text);
    else if (type === 'said') current?.answer.push(text);
    else if (type === 'compaction') { actions.push({ kind: 'compaction' }); if (current) current.compacted = true; }
    if (type !== 'call') continue;
    increment(tools, name);
    used(current, named[kind] ?? name, command ? [command] : []);
    if (kind === 'edit') { actions.push({ kind: 'edit', ...(failed ? { failed } : {}) }); if (failed) undone(current); }
    else if (command) { commands.push(command); actions.push(...looked(command, root)); }
    else if (kind === 'read' && file) { reads.push(file); actions.push({ kind: 'read', key: `${path.resolve(root ?? '.', file)} ${JSON.stringify(input)}` }); }
    else if (kind === 'lookup') actions.push({ kind: 'lookup', key: `${name} ${JSON.stringify(input)}` });
    else if (kind === 'skill') skills.push(input?.skill ?? input?.name ?? input?.id ?? 'unknown');
    else if (kind !== 'quiet') actions.push({ kind: 'other' });
  }
  const sum = key => usage.reduce((total, row) => total + row[key], 0);
  return { host, session, root, prompts: turns.length, turns, tools, commands, reads, skills, actions, contextSeen, modelCalls: usage.length,
    tokens: usage.length ? { input: sum('input'), cached: sum('cached'), output: sum('output') } : null, window: window([]) };
}

function window(stamps) {
  const sorted = stamps.filter(Boolean).sort();
  return { first: sorted[0] ?? null, last: sorted.at(-1) ?? null };
}

// A failure's key: the event, the Craft command for a command, and the reason code.
const failureKey = (event, command, reason) => [event, command, reason ?? 'unknown'].filter(Boolean).join(':');

export function readTranscript(file) {
  const records = lines(file);
  if (records.some(r => r.type === 'host_session')) return hosted(records);
  if (records.some(r => r.type === 'session_meta')) return codex(records);
  if (records.some(r => r.type === 'assistant' || r.type === 'user')) return claude(records);
  throw new Error('unrecognized transcript: expected a Claude Code session or a Codex rollout');
}

// The session's own raw events: the retained log filtered by the session pseudonym that
// `craft` records (HMAC-SHA-256 of the host session under the project key, 32 hex digits).
export function sessionEvents(root, session) {
  const directory = path.join(root, '.craft', 'state', 'telemetry');
  let key;
  try { ({ key } = JSON.parse(fs.readFileSync(path.join(directory, 'key.json'), 'utf8'))); } catch { return []; }
  const id = createHmac('sha256', key).update(session).digest('hex').slice(0, 32);
  return ['events.jsonl.1', 'events.jsonl'].flatMap(name => fs.existsSync(path.join(directory, name)) ? lines(path.join(directory, name)) : [])
    .filter(event => event.schemaVersion === 1 && event.sessionId === id);
}

// The simple commands of a shell command line as word lists: heredoc bodies dropped, quotes
// removed, split at unquoted separators. Best effort, like every transcript count here.
export function simpleCommands(line) {
  const text = String(line), commands = [];
  let words = [], word = null, quote = null, heredocs = [];
  const endWord = () => { if (word !== null) words.push(word); word = null; };
  const endCommand = () => { endWord(); if (words.length) commands.push(words); words = []; };
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (quote) {
      if (c === quote) quote = null;
      else if (c === '\\' && quote === '"' && i + 1 < text.length) word += text[++i];
      else word += c;
      continue;
    }
    if (c === "'" || c === '"') { quote = c; word ??= ''; continue; }
    if (c === '\\' && i + 1 < text.length) { word = (word ?? '') + text[++i]; continue; }
    if (c === '<' && text[i + 1] === '<' && text[i + 2] !== '<') {
      const match = /^<<-?\s*(['"]?)([A-Za-z_][\w-]*)\1/.exec(text.slice(i));
      if (match) { endWord(); heredocs.push(match[2]); i += match[0].length - 1; continue; }
    }
    if (c === '\n') {
      endCommand();
      // A heredoc's body runs from the next line to its delimiter, and is not a command.
      for (const delimiter of heredocs) {
        const end = text.slice(i + 1).search(new RegExp(`^\\s*${delimiter}\\s*$`, 'm'));
        if (end < 0) { i = text.length; break; }
        const close = text.indexOf('\n', i + 1 + end);
        i = close < 0 ? text.length : close;
      }
      heredocs = [];
      continue;
    }
    if (';&|(){}`'.includes(c) || (c === '$' && text[i + 1] === '(')) { endCommand(); continue; }
    if (/\s/.test(c)) { endWord(); continue; }
    word = (word ?? '') + c;
  }
  endCommand();
  return commands;
}

// The Craft command a simple command runs: `craft <name>` where `craft` (or a path ending in
// it) is the executable, or an `npm run` script of Craft's; otherwise null.
export function craftCommand(words) {
  let at = 0;
  while (at < words.length && (/^[A-Za-z_][A-Za-z0-9_]*=/.test(words[at]) || WRAPPERS.has(words[at]))) at++;
  const [executable, first, second] = words.slice(at);
  if (!executable) return null;
  const name = executable.split(/[\\/]/).at(-1);
  if (name === 'craft' || name === 'craft.exe') return first && /^[a-z][a-z-]*$/.test(first) ? first : null;
  if (name === 'npm' && first === 'run' && SCRIPTS.has(second)) return second;
  return null;
}

const percentile = (sorted, p) => sorted.length ? sorted[Math.min(sorted.length - 1, Math.ceil(p * sorted.length) - 1)] : null;

export function audit(transcript, events, report, expected = []) {
  const names = {}, diagnostics = {}, guidance = {};
  for (const event of events) {
    increment(names, event.name);
    if (event.outcome === 'failure') increment(diagnostics, failureKey(event.name, event.attributes?.command, event.reasonCode));
    if (event.name === 'guidance.selected' && event.attributes?.skill) increment(guidance, event.attributes.skill);
  }
  const hookMs = events.filter(e => e.name === 'host.hook' && Number.isFinite(e.durationMs)).map(e => e.durationMs).sort((a, b) => a - b);
  const craftCommands = {};
  for (const line of transcript.commands) {
    for (const words of simpleCommands(line)) {
      const name = craftCommand(words);
      if (name) increment(craftCommands, name);
    }
  }
  // Events the log rotated out are kept as the session's summary; no event is in both.
  const summary = report?.summary ?? null;
  let eventCount = events.length, locatesKept = 0, discoveriesKept = 0;
  if (summary) {
    eventCount += summary.events;
    for (const [name, n] of Object.entries(summary.names)) increment(names, name, n);
    for (const [skill, n] of Object.entries(summary.guidance)) increment(guidance, skill, n);
    for (const f of summary.failures) increment(diagnostics, failureKey(f.event ?? 'other', f.command, f.reason), f.count);
    locatesKept = summary.locates; discoveriesKept = summary.discoveries;
  }
  const searches = transcript.commands.filter(command => SEARCH.test(command)).length;
  const rereads = transcript.reads && transcript.reads.length - new Set(transcript.reads).size;
  // A lookup the agent ran can show in the transcript, in Craft's events, or both: count it once.
  // A literal locate, or a prompt-time lookup searching its gaps, records that search as a
  // child, so only discovery outside a locate command or another discovery adds to it.
  const locates = new Set(events.filter(e => e.name === 'cli.command' && e.attributes?.command === 'locate').map(e => e.operationId));
  const nested = new Set([...locates, ...events.filter(e => e.name === 'discovery.completed').map(e => e.operationId)]);
  const discoveries = events.filter(e => e.name === 'discovery.completed' && !nested.has(e.parentOperationId)).length;
  const ran = Object.entries(craftCommands).filter(([name]) => LOOKUPS.has(name)).reduce((t, [, n]) => t + n, 0);
  const lookups = Math.max(ran, locates.size + locatesKept) + discoveries + discoveriesKept;
  const keptHooks = summary?.hooks ?? { count: 0, maxMs: null };
  const maxMs = [hookMs.at(-1), keptHooks.maxMs].filter(Number.isFinite);
  const card = {
    host: transcript.host, window: transcript.window, prompts: transcript.prompts,
    agent: { modelCalls: transcript.modelCalls, tokens: transcript.tokens ?? null, toolCalls: Object.values(transcript.tools).reduce((t, n) => t + n, 0),
      tools: transcript.tools, searchCommands: searches, fileReads: transcript.reads?.length ?? null, rereads,
      afterCompaction: transcript.actions ? repeatedAfterCompaction(transcript.actions) : null, skillsInvoked: transcript.skills, craftCommands },
    craft: { events: eventCount, source: report?.source ?? (events.length ? 'events' : 'none'), eventNames: names, lookups,
      // Percentiles cover retained hooks only; a summary keeps their count and slowest run.
      hooks: { count: hookMs.length + keptHooks.count, p50Ms: percentile(hookMs, 0.5), p95Ms: percentile(hookMs, 0.95), maxMs: maxMs.length ? Math.max(...maxMs) : null },
      guidanceSelected: guidance, failures: diagnostics, features: report?.features ?? null, completeHistory: report?.storage?.completeHistory ?? null,
      retainedFrom: report?.window?.first ?? null, summarized: summary !== null },
  };
  card.trace = trace(transcript.turns ?? [], expected);
  // Where the host does not record what a hook showed, a step not seen may still have been given.
  if (transcript.contextSeen === false) for (const row of card.trace) if (row.triggered === false) row.triggered = null;
  card.signals = signals(card);
  return card;
}

function signals(card) {
  const found = [], count = name => card.craft.eventNames[name] ?? 0;
  if (card.craft.events === 0) found.push('craft-silent: no Craft event is attributed to this session');
  if (card.prompts > 0 && count('host.hook') > 0 && count('routing.completed') === 0) found.push('no-routing: prompts arrived but no work was routed');
  if (card.craft.events > 0 && count('guidance.selected') === 0) found.push('no-guidance: no skill was selected for the agent');
  for (const [failure, n] of Object.entries(card.craft.failures)) {
    if (card.prompts > 0 && n >= card.prompts) found.push(`repeated-failure: ${failure} ×${n}, at least once per prompt`);
  }
  if (card.agent.searchCommands >= MANY_SEARCHES && card.craft.lookups === 0) {
    found.push(`search-without-lookup: ${card.agent.searchCommands} shell searches, no Craft lookup`);
  }
  if ((card.agent.rereads ?? 0) >= MANY_REREADS) found.push(`rereads: ${card.agent.rereads} repeated file reads`);
  const again = card.agent.afterCompaction, repeats = (again?.reads ?? 0) + (again?.lookups ?? 0);
  if (repeats >= MANY_REREADS) found.push(`repeats-after-compaction: ${repeats} reads or lookups made again with nothing new between them`);
  if ((card.craft.hooks.maxMs ?? 0) > SLOW_HOOK_MS) found.push(`slow-hook: slowest hook ${card.craft.hooks.maxMs} ms`);
  if (!card.craft.summarized && card.craft.completeHistory === false && card.craft.retainedFrom && card.window.first && Date.parse(card.craft.retainedFrom) - Date.parse(card.window.first) > START_SLACK_MS) {
    found.push(`history-truncated: Craft events before ${card.craft.retainedFrom} were rotated out of the local log`);
  }
  for (const row of card.trace) {
    if (row.editedReadOnly) found.push(`edit-in-read-only: request ${row.request} (${row.intent}) wrote files`);
    if (row.triggered === false) found.push(`not-triggered: request ${row.request} was not shown ${row.expected}`);
  }
  return found;
}

const show = value => value === null || value === undefined ? 'unknown'
  : typeof value === 'object' ? (Object.entries(value).map(([k, v]) => `${k} ${v}`).join(', ') || 'none') : String(value);

export function markdown(card) {
  const rows = [
    ['Host, prompts', `${card.host}, ${card.prompts}`], ['Window', `${show(card.window.first)} – ${show(card.window.last)}`],
    ['Model calls', show(card.agent.modelCalls)], ['Tokens', show(card.agent.tokens)],
    ['Tool calls', `${card.agent.toolCalls} (${show(card.agent.tools)})`], ['Shell searches', show(card.agent.searchCommands)],
    ['File reads, rereads', `${show(card.agent.fileReads)}, ${show(card.agent.rereads)}`],
    ['Compactions, repeated reads and lookups after one', show(card.agent.afterCompaction)],
    ['Skills invoked by the agent', card.agent.skillsInvoked ? (card.agent.skillsInvoked.join(', ') || 'none') : 'unknown'],
    ['Craft commands run', show(card.agent.craftCommands)], ['Craft events', `${show(card.craft.events)} (from ${card.craft.source})`],
    ['Hooks', `${card.craft.hooks.count} (p50 ${show(card.craft.hooks.p50Ms)} ms, p95 ${show(card.craft.hooks.p95Ms)} ms, max ${show(card.craft.hooks.maxMs)} ms)`],
    ['Routing, lookups, checkpoints', [card.craft.eventNames['routing.completed'] ?? 0, card.craft.lookups, card.craft.eventNames['checkpoint.saved'] ?? 0].join(', ')],
    ['Guidance selected', show(card.craft.guidanceSelected)], ['Failures', show(card.craft.failures)],
    ['Complete Craft history', show(card.craft.completeHistory)],
  ];
  return [`| Measure | Value |`, `|---|---|`, ...rows.map(([k, v]) => `| ${k} | ${v} |`), '',
    card.signals.length ? card.signals.map(s => `- ${s}`).join('\n') : 'No signals.', ...(card.trace?.some(row => row.intent || row.expected) ? [traceMarkdown(card.trace)] : []), ''].join('\n');
}

function craftReport(root, session) {
  const child = spawnSync(nativeBinary(), ['telemetry-report', '--root', root, '--session', session], { encoding: 'utf8', shell: false, windowsHide: true });
  try { return child.status === 0 ? JSON.parse(child.stdout) : null; } catch { return null; }
}

if (process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1])) {
  try {
    const args = process.argv.slice(2), json = args.includes('--json');
    const at = args.indexOf('--root'), root = at >= 0 ? args[at + 1] : undefined;
    const expected = args.flatMap((arg, i) => arg === '--expect' ? [args[i + 1] === '-' ? null : args[i + 1]] : []);
    const files = args.filter((arg, i) => !arg.startsWith('--') && !['--root', '--expect'].includes(args[i - 1]));
    if (files.length !== 1) throw new Error('usage: npm run eval:audit -- <host-transcript.jsonl> [--root <project>] [--expect <guidance|->]... [--json]');
    const transcript = readTranscript(path.resolve(files[0]));
    const project = path.resolve(root ?? transcript.root ?? '.');
    if (!transcript.session) throw new Error('the transcript names no session');
    const card = audit(transcript, sessionEvents(project, transcript.session), craftReport(project, transcript.session), expected);
    process.stdout.write(json ? `${JSON.stringify(card, null, 2)}\n` : markdown(card));
  } catch (error) { process.stderr.write(`${error.message}\n`); process.exitCode = 2; }
}
