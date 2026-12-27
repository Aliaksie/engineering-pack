// What a session of GitHub Copilot CLI, OpenCode or Antigravity CLI left behind, as rows the session
// audit reads. Each host's format is its own and changes between versions; what it does not carry
// is left out, never filled in.
//   { type: 'host_session', host, id, cwd, contextSeen }   `contextSeen`: hook context is in the record
//   { type: 'request' } | { type: 'context', text } | { type: 'said', text } | { type: 'compaction' }
//   { type: 'call', name, kind, input, command?, path?, failed? }   kind: shell, edit, read, lookup, skill, quiet, other
//   { type: 'usage', model, input, cached, output }        one model call, `input` without the cached part
const KINDS = {
  copilot: { bash: 'shell', powershell: 'shell', apply_patch: 'edit', edit: 'edit', create: 'edit', view: 'read', rg: 'lookup', grep: 'lookup', glob: 'lookup',
    skill: 'skill', report_intent: 'quiet', update_todo: 'quiet', read_bash: 'quiet', list_bash: 'quiet', web_fetch: 'quiet' },
  opencode: { shell: 'shell', bash: 'shell', edit: 'edit', write: 'edit', patch: 'edit', apply_patch: 'edit', read: 'read', grep: 'lookup', glob: 'lookup', list: 'lookup',
    skill: 'skill', todowrite: 'quiet', todoread: 'quiet', webfetch: 'quiet' },
  antigravity: { run_command: 'shell', write_file: 'edit', write_to_file: 'edit', edit_file: 'edit', replace_file_content: 'edit', multi_replace_file_content: 'edit',
    view_file: 'read', read_file: 'read', grep_search: 'lookup', find_by_name: 'lookup', list_dir: 'lookup' },
};
const call = (host, name, input, failed) => {
  // A tool not known here may have written a file.
  const kind = Object.hasOwn(KINDS[host], name) ? KINDS[host][name] : 'other';
  const command = kind === 'shell' ? input?.command ?? input?.CommandLine : undefined, path = kind === 'read' ? input?.path ?? input?.filePath ?? input?.AbsolutePath : undefined;
  return { type: 'call', name, kind, input, ...(command ? { command } : {}), ...(path ? { path } : {}), ...(failed ? { failed: true } : {}) };
};

/** The rows of a Copilot session's `events.jsonl`, and the version that wrote it. */
export function copilotRows(events) {
  const start = events.find(event => event.type === 'session.start')?.data ?? {};
  const failed = new Set(events.filter(event => event.type === 'tool.execution_complete' && event.data.success === false).map(event => event.data.toolCallId));
  const rows = [{ type: 'host_session', host: 'copilot', id: start.sessionId, cwd: start.context?.cwd, contextSeen: true }];
  let waiting = [];
  for (const { type, data = {} } of events) {
    // The hooks of a prompt end before the prompt itself is recorded.
    if (type === 'hook.end' && /^(?:sessionStart|userPromptSubmitted)$/.test(data.hookType) && data.output?.additionalContext) waiting.push({ type: 'context', text: data.output.additionalContext });
    else if (type === 'user.message') { rows.push({ type: 'request' }, ...waiting); waiting = []; }
    else if (type === 'assistant.message' && data.content) rows.push({ type: 'said', text: data.content });
    else if (type === 'tool.execution_start') rows.push(call('copilot', data.toolName, data.arguments, failed.has(data.toolCallId)));
    else if (type === 'session.compaction_complete') rows.push({ type: 'compaction' });
    else if (type === 'session.usage_record' && data.usage) {
      const cached = data.usage.cacheReadTokens ?? 0;
      rows.push({ type: 'usage', model: data.usage.model ?? data.model, input: data.usage.inputTokens - cached, cached, output: data.usage.outputTokens });
    }
  }
  return { rows, version: start.copilotVersion ?? null };
}

/** The rows of an OpenCode session from its stored messages and the instructions its plugins added. */
export function opencodeRows({ id, cwd, messages, instructions }) {
  const rows = [{ type: 'host_session', host: 'opencode', id, cwd, contextSeen: true }];
  for (const { type, data } of messages) {
    // Only the latest text of each instruction is kept, so it counts for the first request.
    if (type === 'user') rows.push({ type: 'request' }, ...(rows.some(row => row.type === 'request') ? [] : instructions.map(text => ({ type: 'context', text }))));
    if (type === 'compaction') rows.push({ type: 'compaction' });
    if (type !== 'assistant') continue;
    for (const part of data.content ?? []) {
      if (part.type === 'text' && part.text) rows.push({ type: 'said', text: part.text });
      else if (part.type === 'tool') rows.push(call('opencode', part.name ?? part.tool, part.state?.input, part.state?.status === 'error'));
    }
    if (data.tokens) rows.push({ type: 'usage', model: data.model?.id, input: data.tokens.input + (data.tokens.cache?.write ?? 0), cached: data.tokens.cache?.read ?? 0,
      output: data.tokens.output + (data.tokens.reasoning ?? 0) });
  }
  return rows;
}

/** The rows of an Antigravity `stream-json` answer. It does not show what hooks added. */
export function antigravityRows(events, model) {
  const init = events.find(event => event.event === 'init');
  const rows = [{ type: 'host_session', host: 'antigravity', id: init?.conversation_id, cwd: init?.init?.cwd, contextSeen: false }], said = new Map();
  for (const { step_update: step } of events.filter(event => event.event === 'step_update')) {
    if (step.step_type === 'agent_response' && step.text_delta) said.set(step.step_index, (said.get(step.step_index) ?? '') + step.text_delta);
    if (step.state === 'ACTIVE') continue;
    if (step.step_type === 'user_input') rows.push({ type: 'request' });
    else if (step.step_type === 'tool') rows.push(call('antigravity', step.tool_name, step.tool_info?.parameters, step.state !== 'DONE'));
    else if (step.step_type === 'agent_response') {
      if (said.get(step.step_index)?.trim()) rows.push({ type: 'said', text: said.get(step.step_index) });
      if (step.usage) rows.push({ type: 'usage', model, input: step.usage.input_tokens, cached: step.usage.cache_read_tokens ?? 0, output: step.usage.output_tokens });
    }
  }
  return rows;
}

/** The models that answered, sorted; empty when the host named none. */
export const modelsOf = rows => [...new Set(rows.filter(row => row.type === 'usage' && row.model).map(row => row.model))].sort();
