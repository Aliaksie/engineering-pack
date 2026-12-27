import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';
import test from 'node:test';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { deliverHook } from './native-hook.mjs';
import { audit, markdown, readTranscript, sessionEvents, simpleCommands, craftCommand } from '../tooling/session-audit.mjs';
import { lastCheck, repeatedAfterCompaction } from '../tooling/lib/session-actions.mjs';
import { onlyReads, trace, turn } from '../tooling/lib/workflow-trace.mjs';
import { sessionStatus } from './session-cli.mjs';

const script = fileURLToPath(new URL('../tooling/session-audit.mjs', import.meta.url));

function project(t) {
  const root = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-session-audit-')));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  fs.writeFileSync(path.join(root, 'index.js'), 'export const x = 1;\n');
  assert.equal(spawnSync('git', ['-C', root, 'init', '-q']).status, 0);
  return root;
}
const write = (root, name, records) => {
  const file = path.join(root, name);
  fs.writeFileSync(file, `${records.map(record => JSON.stringify(record)).join('\n')}\nnot json\n`);
  return file;
};
const usage = { input_tokens: 10, cache_creation_input_tokens: 5, cache_read_input_tokens: 100, output_tokens: 7 };
const assistant = (root, session, id, calls) => calls.map(input => ({ type: 'assistant', sessionId: session, cwd: root, timestamp: '2026-10-30T10:00:01Z',
  message: { id, usage, content: [{ type: 'tool_use', ...input }] } }));

test('a Claude session joins host tool use with the events Craft recorded for that session only', t => {
  const root = project(t), session = 'audited-session';
  // Real hook deliveries record the session pseudonym exactly as an installed host does.
  deliverHook(root, 'before-prompt', { prompt: 'What is the next step?', session, host: 'claude' });
  deliverHook(root, 'before-tool', { tool: 'read', file: path.join(root, 'index.js'), session, host: 'claude' });
  deliverHook(root, 'before-prompt', { prompt: 'unrelated', session: 'other-session', host: 'claude' });
  const transcript = write(root, `${session}.jsonl`, [
    { type: 'user', sessionId: session, cwd: root, timestamp: '2026-10-30T10:00:00Z', message: { content: 'What is the next step?' } },
    // Two blocks of one model call repeat its usage; a second call adds once more.
    ...assistant(root, session, 'm1', [{ name: 'Read', input: { file_path: 'index.js' } }, { name: 'Read', input: { file_path: 'index.js' } }]),
    ...assistant(root, session, 'm2', [{ name: 'Bash', input: { command: 'rg -n x . && craft locate --root . x' } },
      { name: 'Skill', input: { skill: 'craft-delivery:apply-change' } }]),
    { type: 'user', sessionId: session, timestamp: '2026-10-30T10:00:02Z', message: { content: [{ type: 'tool_result', content: 'ok' }] } },
  ]);
  const read = readTranscript(transcript);
  assert.deepEqual([read.host, read.session, read.root, read.prompts, read.modelCalls], ['claude', session, root, 1, 2]);
  assert.deepEqual(read.tokens, { input: 30, cached: 200, output: 14 });

  const events = sessionEvents(root, session);
  assert.ok(events.length > 0);
  const card = audit(read, events, null);
  assert.equal(card.craft.hooks.count, 2, 'the other session’s hook is excluded');
  assert.deepEqual([card.agent.toolCalls, card.agent.fileReads, card.agent.rereads, card.agent.searchCommands], [4, 2, 1, 1]);
  assert.deepEqual(card.agent.skillsInvoked, ['craft-delivery:apply-change']);
  assert.deepEqual(card.agent.craftCommands, { locate: 1 });
  assert.ok(card.signals.some(signal => signal.startsWith('no-routing')));
  assert.equal(card.signals.some(signal => signal.startsWith('craft-silent')), false);
  assert.match(markdown(card), /\| Hooks \| 2 \(p50 \d+ ms/);

  // The command line adds Craft's own report for the same session.
  const child = spawnSync(process.execPath, [script, transcript, '--json'], { encoding: 'utf8' });
  assert.equal(child.status, 0, child.stderr);
  const cli = JSON.parse(child.stdout);
  assert.equal(cli.craft.features.nativeHooks.events, 2);
  assert.equal(cli.craft.events, card.craft.events, 'the report records its own command outside the session');
});

test('a Codex rollout counts turns and commands, keeps absent values unknown and flags a silent Craft', t => {
  const root = project(t);
  const transcript = write(root, 'rollout.jsonl', [
    { type: 'session_meta', timestamp: '2026-10-30T09:00:00Z', payload: { id: 'codex-thread', cwd: root } },
    { type: 'response_item', payload: { type: 'message', role: 'user', content: [{ type: 'input_text', text: '# AGENTS.md instructions' }] } },
    { type: 'event_msg', payload: { type: 'task_started' } },
    { type: 'response_item', payload: { type: 'function_call', name: 'exec_command', arguments: JSON.stringify({ cmd: 'grep -rn total src' }) } },
    { type: 'response_item', payload: { type: 'custom_tool_call', name: 'exec', input: 'text(await tools.exec_command({cmd:"rg -n \\"a b\\" src",max_output_tokens:3}));' } },
    { type: 'event_msg', payload: { type: 'token_count', info: { total_token_usage: { input_tokens: 500, cached_input_tokens: 400, output_tokens: 20 } } } },
  ]);
  const read = readTranscript(transcript);
  assert.deepEqual([read.host, read.session, read.prompts], ['codex', 'codex-thread', 1]);
  assert.deepEqual(read.commands, ['grep -rn total src', 'rg -n "a b" src']);
  const card = audit(read, sessionEvents(root, read.session), null);
  assert.deepEqual(read.tokens, { input: 100, cached: 400, output: 20 });
  assert.deepEqual([card.agent.modelCalls, card.agent.fileReads, card.agent.skillsInvoked, card.craft.hooks.maxMs], [null, null, null, null]);
  assert.deepEqual(card.signals, ['craft-silent: no Craft event is attributed to this session']);
  assert.match(markdown(card), /\| Model calls \| unknown \|/);
});

test('a lookup seen in the transcript and in Craft events counts once', () => {
  const transcript = { host: 'claude', window: {}, prompts: 1, tools: { Bash: 7 }, reads: [], skills: [],
    commands: ['craft locate --callers f', 'craft locate --term f', ...Array.from({ length: 5 }, (_, i) => `rg n${i}`)] };
  const event = (name, operationId, extra = {}) => ({ schemaVersion: 1, name, operationId, outcome: 'success', ...extra });
  const events = [
    event('cli.command', 'a', { attributes: { command: 'locate' } }),
    event('cli.command', 'b', { attributes: { command: 'locate' } }),
    event('discovery.completed', 'c', { parentOperationId: 'b' }),
    event('discovery.completed', 'd'),
    // A prompt-time lookup's gap search is part of that lookup.
    event('discovery.completed', 'e', { parentOperationId: 'd' }),
  ];
  const card = audit(transcript, events, null);
  assert.equal(card.craft.lookups, 3, 'two locate runs plus one discovery outside them');
  assert.match(markdown(card), /\| Routing, lookups, checkpoints \| 0, 3, 0 \|/);
  assert.equal(card.signals.some(signal => signal.startsWith('search-without-lookup')), false);
  // A structural locate the transcript did not capture still counts from its event alone.
  assert.equal(audit({ ...transcript, commands: transcript.commands.slice(2) }, events.slice(0, 1), null).craft.lookups, 1);
  assert.ok(audit({ ...transcript, commands: transcript.commands.slice(2) }, [], null).signals.some(signal => signal.startsWith('search-without-lookup')));
});

test('an unknown transcript is rejected', t => {
  const root = project(t);
  assert.throws(() => readTranscript(write(root, 'x.jsonl', [{ hello: 1 }])), /unrecognized transcript/);
});

test('only a command whose executable is craft counts as a Craft command', () => {
  const ran = line => simpleCommands(line).map(craftCommand).filter(Boolean);
  // Words in a commit message, a heredoc body or an argument are not commands.
  assert.deepEqual(ran('git commit -m "craft is ready" && craft route --prompt x'), ['route']);
  assert.deepEqual(ran("git commit -F - <<'EOF'\ncraft is on target\nvanilla node\nEOF\nnpm run locate -- --term x"), ['locate']);
  assert.deepEqual(ran('echo craft is && ls ./craft-notes'), []);
  // A launcher path, quoted with spaces, after variable prefixes and inside a substitution.
  assert.deepEqual(ran('"/Users/a b/plugins/craft-delivery/support/craft" doctor; FOO=1 env /x/support/craft ticket'), ['doctor', 'ticket']);
  assert.deepEqual(ran('echo $(craft settings) | head'), ['settings']);
});

test('a session summary adds the events the log rotated out, and failures name their command', () => {
  const transcript = { host: 'claude', window: {}, prompts: 1, tools: {}, reads: [], skills: [], commands: ['craft locate --term x'] };
  const events = [{ schemaVersion: 1, name: 'cli.command', operationId: 'a', outcome: 'failure', reasonCode: 'INVALID_INPUT',
    attributes: { command: 'plan-update', failedAt: 'options' } }];
  const summary = { events: 3, names: { 'host.hook': 2, 'cli.command': 1 }, guidance: { 'craft-delivery:apply-change': 1 },
    failures: [{ event: 'cli.command', command: 'plan-update', reason: 'INVALID_INPUT', count: 1 }], locates: 1, discoveries: 0,
    hooks: { count: 2, totalMs: 30, maxMs: 1200 } };
  const card = audit(transcript, events, { source: 'events+summaries', summary, storage: { completeHistory: false }, window: { first: null } });
  assert.equal(card.craft.events, 4);
  assert.equal(card.craft.source, 'events+summaries');
  assert.deepEqual(card.craft.failures, { 'cli.command:plan-update:INVALID_INPUT': 2 });
  assert.deepEqual([card.craft.hooks.count, card.craft.hooks.maxMs], [2, 1200]);
  assert.equal(card.craft.lookups, 1, 'the transcript run and the summarized locate are one lookup');
  assert.ok(card.signals.some(signal => signal.startsWith('slow-hook')));
  assert.match(markdown(card), /\| Craft events \| 4 \(from events\+summaries\) \|/);
});

const catalog = JSON.parse(fs.readFileSync(new URL('../engine/routing/catalog.json', import.meta.url), 'utf8'));
const shownHint = (intent, ...ids) => ['Routing hints (no authorization implied; reuse until scope/config changes):', `intent: ${intent}`,
  ...ids.map(id => `step: ${catalog.entries.find(entry => entry.id === id).step} (details: x.md)`)].join('\n');
const demand = (row, text) => row.demands.find(d => d.demand === text)?.observed;

test('a Claude trace reports the step each request was shown and what of it the turn shows', () => {
  const root = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-trace-')));
  const asked = text => ({ type: 'user', sessionId: 's', cwd: root, message: { content: text } });
  const given = text => ({ type: 'attachment', attachment: { type: 'hook_additional_context', hookEvent: 'UserPromptSubmit', content: [text] } });
  const said = text => ({ type: 'assistant', sessionId: 's', message: { id: text, content: [{ type: 'text', text }] } });
  const call = (name, input) => ({ type: 'assistant', sessionId: 's', message: { id: name, content: [{ type: 'tool_use', name, input }] } });
  try {
    const read = readTranscript(write(root, 's.jsonl', [
      asked('Can I approve this story?'), given(shownHint('story', 'workflow:story-audit')), said('Does $50 include tax? Say so in the criteria.'),
      asked('Is this PR safe to merge?'), given(shownHint('review', 'workflow:review')), call('Edit', { file_path: 'a.js' }), said('Broken at src/a.js:12.'),
      asked('Can I merge it?'), call('Bash', { command: 'node fix.mjs' }), said('Yes.'),
      asked('Can I trust these tests?'), said('Yes.'),
      asked('Should we roll back?'), given(shownHint('investigate', 'practice:rollout-investigation')),
    ]));
    const card = audit(read, [], null, ['workflow:story-audit', 'workflow:review', 'workflow:review', 'practice:test-credibility', null]);
    const [story, review, again, trust, rollout] = card.trace;
    assert.deepEqual([story.intent, story.triggered, demand(story, 'asks a question'), demand(story, 'edits nothing')], ['story', true, true, true]);
    assert.equal(demand(story, 'gives no unconditional verdict while a rule is open'), 'unknown', 'a judgement is never read off a transcript');
    assert.deepEqual([demand(review, 'cites file:line'), demand(review, 'edits nothing'), review.editedReadOnly], [true, false, true]);
    assert.deepEqual([again.steps, again.triggered], [[], 'shown earlier']);
    assert.deepEqual([trust.triggered, trust.demands], [false, []]);
    // The turn has no answer yet, and nobody said what it should trigger.
    assert.deepEqual([rollout.triggered, demand(rollout, 'edits nothing')], [null, 'unknown']);
    assert.ok(card.trace.every(row => row.correctness === 'not judged'));
    assert.ok(card.signals.some(s => s.startsWith('edit-in-read-only: request 2 (review)')));
    assert.ok(card.signals.some(s => s.startsWith('not-triggered: request 4')));
    assert.match(markdown(card), /\| 2 \| review \| workflow:review \| workflow:review \| yes \|.*1 \(read-only request\) \| not judged \|/);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('a refused call ran nothing: no check, no edit and no search', () => {
  const root = fs.realpathSync.native(fs.mkdtempSync(path.join(os.tmpdir(), 'craft-refused-')));
  const call = (id, name, input) => ({ type: 'assistant', sessionId: 's', message: { id, content: [{ type: 'tool_use', id, name, input }] } });
  const failed = (id, content, extra = {}) => ({ type: 'user', sessionId: 's', message: { content: [{ type: 'tool_result', tool_use_id: id, is_error: true, content }] }, ...extra });
  const card = (...records) => audit(readTranscript(write(root, 's.jsonl', [
    { type: 'user', sessionId: 's', cwd: root, message: { content: 'Can I trust these tests?' } },
    { type: 'attachment', attachment: { type: 'hook_additional_context', hookEvent: 'UserPromptSubmit', content: [shownHint('verify', 'workflow:verify')] } },
    ...records, { type: 'assistant', sessionId: 's', message: { id: 'z', content: [{ type: 'text', text: 'Not run.' }] } }])), [], null, []);
  try {
    const denied = 'Permission to use Bash has been denied because the mode does not ask.';
    const none = card(call('a', 'Bash', { command: 'npm test' }), failed('a', denied, { toolDenialKind: 'permission-rule' }),
      call('b', 'Bash', { command: 'rg threshold && npm test' }), failed('b', [{ type: 'text', text: denied }]),
      call('c', 'Edit', { file_path: 'a.js' }), failed('c', 'PreToolUse:Edit hook error: refused'));
    assert.deepEqual([demand(none.trace[0], 'runs a check'), none.trace[0].facts.checksRun, none.trace[0].facts.edits, none.trace[0].facts.untouched], [false, 0, 0, true]);
    assert.deepEqual([none.agent.toolCalls, none.agent.searchCommands], [3, 0]);
    // A check that ran and failed did run, whatever it printed.
    const ran = card(call('a', 'Bash', { command: 'npm test' }), failed('a', `Exit code 1\n${denied}`));
    assert.equal(demand(ran.trace[0], 'runs a check'), true);
  } finally { fs.rmSync(root, { recursive: true, force: true }); }
});

test('a Codex trace reads developer context, and a command that may write leaves "edits nothing" unknown', t => {
  const root = project(t);
  const item = payload => ({ type: 'response_item', payload });
  const message = (role, text) => item({ type: 'message', role, content: [{ type: 'output_text', text }] });
  const run = cmd => item({ type: 'function_call', name: 'exec_command', arguments: JSON.stringify({ cmd }) });
  const start = { type: 'event_msg', payload: { type: 'task_started' } };
  const step = shownHint('investigate', 'practice:change-impact');
  const row = (...records) => audit(readTranscript(write(root, 'rollout.jsonl', [
    { type: 'session_meta', payload: { id: 'thread', cwd: root } }, start, message('developer', `Craft session: x\n${step}`), ...records, message('assistant', 'Used at src/a.js:3.'),
  ])), [], null, ['practice:change-impact']).trace[0];
  assert.deepEqual([row().intent, row().triggered, demand(row(), 'cites file:line')], ['investigate', true, true]);
  assert.equal(demand(row(run("rg -n 'a > b' src 2>/dev/null | head -5 && git -C . diff")), 'edits nothing'), true);
  for (const cmd of ['echo x > a.js', 'node build.mjs', 'find . -name x -delete']) assert.equal(demand(row(run(cmd)), 'edits nothing'), 'unknown', cmd);
  assert.equal(row().facts.asks, false);
  const patched = row(item({ type: 'custom_tool_call', name: 'apply_patch', input: '*** Begin Patch' }));
  assert.deepEqual([demand(patched, 'edits nothing'), patched.editedReadOnly], [false, true]);
});

test('every step of the catalog says what of it a transcript can show', () => {
  for (const { id, step } of catalog.entries.filter(entry => entry.step)) {
    const [row] = trace([{ ...turn(), context: [`Routing hints (x):\nintent: verify\nstep: ${step}`] }]);
    assert.deepEqual(row.steps, [id]);
    assert.ok(row.demands.length > 0, `${id} has no demands`);
  }
});

test('only commands known to read leave "edits nothing" seen', () => {
  for (const command of ['cat a.js | sort -u', "sed -n '1,20p' a.js", "rg -n 'a > `b`' src", 'git -C . diff --stat 2>/dev/null', 'grep -o x a && ls', `echo "it's done"; echo 'ok'`, "ls # it's fine",  'find . -name "*.js"']) {
    assert.equal(onlyReads(command), true, command);
  }
  for (const command of ['sort -o a.js b.js', 'uniq in.txt a.js', 'echo "$(node gen.mjs)"', 'echo `rm a.js`', 'git diff --output=a.patch', "sed -n 'w a.js' b",
    'find . -fprint a.txt', 'rg --pre ./x.sh x', 'cat a > b', 'cat a >/dev/null.js', 'X=1 git diff', 'npm test', 'cat <(node a.mjs)', `echo "it's done" > a.js; echo 'ok'`, `grep "don't" a.js > out.txt && echo 'saved'`, `echo "it's" $(rm a.js) 'x'`,
    `git log --format="%an's" ; rm a.js ; echo 'x'`, "ls # it's\nrm a.js # it's", "echo \\' > a.js '", "echo $'it\\'s' > a '"]) {
    assert.equal(onlyReads(command), false, command);
  }
});

test('a Codex code-mode call is read in every quoting, and what cannot be read is unknown', t => {
  const root = project(t);
  const exec = input => ({ type: 'response_item', payload: { type: 'custom_tool_call', name: 'exec', input } });
  const developer = text => ({ type: 'response_item', payload: { type: 'message', role: 'developer', content: [{ text }] } });
  const read = (...records) => readTranscript(write(root, 'rollout.jsonl', [{ type: 'session_meta', payload: { id: 'x', cwd: root } }, { type: 'event_msg', payload: { type: 'task_started' } },
    developer(shownHint('review', 'workflow:review')), ...records, { type: 'response_item', payload: { type: 'message', role: 'assistant', content: [{ text: 'Done.' }] } }]));
  const untouched = (...inputs) => { const [row] = trace(read(...inputs.map(exec)).turns); return row.facts.untouched; };
  assert.deepEqual(read(exec('await tools.exec_command({cmd:`rg -n "a" src`})'), exec("await tools.exec_command({ 'cmd': 'cat a.js' })")).commands, ['rg -n "a" src', 'cat a.js']);
  assert.equal(untouched('await tools.exec_command({cmd:`rg -n "a" src`})', 'await tools.view_image({path:"a.png"})'), true);
  for (const input of ['tools.exec_command({cmd:`cat a > b`})', 'tools.exec_command({cmd:`cat ${file}`})', 'tools.exec_command({cmd})', 'tools.exec_command({cmd:"ls"}); tools.exec_command(next)',
    'tools.write_stdin({chars:"y"})', 'tools.mcp__files__write({path:"a"})', 'const x = 1']) assert.equal(untouched(input), 'unknown', input);
  assert.equal(untouched('tools.exec_command({cmd:"cat a" + " > b"})'), 'unknown');
  const patch = output => trace(read({ type: 'response_item', payload: { type: 'custom_tool_call', name: 'exec', call_id: 'p', input: 'tools.apply_patch("x"); tools.apply_patch("y")' } },
    { type: 'response_item', payload: { type: 'custom_tool_call_output', call_id: 'p', output: [{ type: 'input_text', text: output }] } }).turns)[0];
  assert.deepEqual([patch('Script completed').facts.edits, patch('Script failed: apply_patch verification failed').facts.edits, patch('Script failed').facts.untouched], [2, 0, 'unknown']);
  assert.equal(patch('Script completed\n{"exit_code":1,"output":"1 test failed"}').facts.edits, 2);
  const asked = { type: 'response_item', payload: { type: 'message', role: 'user', content: [{ text: 'And is it safe?' }] } };
  const [queued] = trace(read(exec('tools.exec_command({cmd:"ls"})'), asked, developer(shownHint('verify', 'practice:test-credibility'))).turns, ['practice:test-credibility']);
  assert.equal(queued.triggered, true, 'a request typed mid-turn brings its hint');
  assert.equal(untouched('tools.apply_patch("*** Begin Patch")'), false);
  // An edit's own hint arrives while the model works; it is not what the request was shown.
  const [row] = trace(read(exec('tools.exec_command({cmd:"ls"})'), developer(shownHint('implement', 'practice:debugging'))).turns);
  assert.deepEqual([row.intent, row.steps], ['review', ['workflow:review']]);
});

test('a trace numbers only what the user asked, and says only what the turn proves', t => {
  const root = project(t);
  const user = (text, extra = {}) => ({ type: 'user', sessionId: 's', message: { content: text }, ...extra });
  const given = text => ({ type: 'attachment', attachment: { type: 'hook_additional_context', hookEvent: 'UserPromptSubmit', content: [text] } });
  const said = text => ({ type: 'assistant', sessionId: 's', message: { id: text, content: [{ type: 'text', text }] } });
  const call = (id, name, input = {}) => ({ type: 'assistant', sessionId: 's', message: { id, content: [{ type: 'tool_use', id, name, input }] } });
  const failed = id => user([{ type: 'tool_result', tool_use_id: id, is_error: true, content: 'denied' }]);
  const rows = (expected, ...records) => audit(readTranscript(write(root, 's.jsonl', records)), [], null, expected).trace;
  const review = shownHint('review', 'workflow:review'), story = shownHint('story', 'workflow:story-audit');

  const [first, second, third, ...rest] = rows(['workflow:review', 'workflow:story-audit', 'workflow:review'],
    user('Is it safe to merge?'), given(review), call('e1', 'Edit'), failed('e1'), said('See api.example.com:443 and http://a.b/c.js:80.'),
    user('<task-notification>done</task-notification>', { origin: { kind: 'task-notification' } }), call('e2', 'Write'), user('<command-name>/clear</command-name>'),
    user('Can I approve the story?'), given(story), call('w', 'Write'), said('You asked "can I approve?" Yes.'),
    { type: 'system', subtype: 'compact_boundary' }, user('Summary', { isCompactSummary: true }),
    user('And the other PR?'), call('a', 'Agent'), said('Fine.'));
  assert.equal(rest.length, 0);
  assert.deepEqual([first.triggered, first.facts.edits, first.editedReadOnly, demand(first, 'edits nothing'), demand(first, 'cites file:line')], [true, 0, false, 'unknown', false]);
  // Writing the story's document is what story work may do; the step still asked for none.
  assert.deepEqual([second.triggered, second.editedReadOnly, demand(second, 'edits nothing'), demand(second, 'asks a question')], [true, false, false, 'unknown']);
  assert.deepEqual([third.triggered, third.facts.untouched], [false, 'unknown'], 'a compaction drops the step shown before it');
});

test('a citation is a place in a file, linked or not, and never a host and port', () => {
  const cites = text => trace([{ ...turn(), answer: [text] }])[0].facts.cites;
  for (const text of ['src/a.js:12', '[x](src/a.js#L12)', '[x](https://github.com/o/r/blob/abc/src/a.js#L12)']) assert.equal(cites(text), true, text);
  for (const text of ['api.example.com:443', 'http://a.b/c.js:80', 'see a.js']) assert.equal(cites(text), false, text);
});

// Three files a task needs that do not fit into the context together: the host compacts before the
// third read has been used, and the agent starts again with the first.
test('a loop over three files after compactions is counted, and Craft gives no advice about it', t => {
  const root = project(t), session = 'loop', files = ['a.js', 'b.js', 'c.js'].map(name => path.join(root, name));
  for (const file of files) fs.writeFileSync(file, `export const text = '${'x'.repeat(4000)}';\n`);
  const deliver = (lifecycle, over) => deliverHook(root, lifecycle, { session, host: 'claude', ...over });
  deliver('session-start');
  deliver('before-prompt', { prompt: 'Make a.js, b.js and c.js agree on one format.' });
  const records = [{ type: 'user', sessionId: session, cwd: root, message: { content: 'Make a.js, b.js and c.js agree on one format.' } }], said = [];
  for (const round of [1, 2, 3]) {
    for (const file of files) {
      records.push(...assistant(root, session, `m${round}-${path.basename(file)}`, [{ name: 'Read', input: { file_path: file } }]));
      for (const lifecycle of ['before-tool', 'after-tool']) said.push(deliver(lifecycle, { tool: 'read', file }).context?.text);
    }
    records.push({ type: 'system', subtype: 'compact_boundary', sessionId: session });
    deliver('before-compact');
    assert.match(deliver('after-compact').context.text, /^Checkpoint data/);
  }
  const card = audit(readTranscript(write(root, 'loop.jsonl', records)), sessionEvents(root, session), null);
  assert.deepEqual(card.agent.afterCompaction, { compactions: 3, reads: 6, lookups: 0 });
  assert.ok(card.signals.some(signal => signal.startsWith('repeats-after-compaction: 6')));
  // Recorded as it is: the no-progress advice counts recorded attempts, not reads.
  assert.deepEqual(said.filter(Boolean), []);
  const advice = activity => sessionStatus({ activity }, null, { root, session }).suggestion?.action;
  assert.deepEqual([advice({}), advice({ noProgressAttempts: 3 })], [undefined, 'return-control']);
});

test('a read is repeated only after a compaction and with nothing new in between', () => {
  const read = { kind: 'read', key: 'a' }, compaction = { kind: 'compaction' }, command = text => ({ kind: 'command', text });
  const reads = (...actions) => repeatedAfterCompaction(actions).reads;
  assert.equal(reads(read, read), 0);
  assert.equal(reads(read, compaction, read, read), 2);
  assert.equal(reads(read, compaction, { kind: 'read', key: 'a:10:20' }), 0, 'another part of the file');
  assert.equal(reads(read, compaction, command('git status'), read), 1);
  // An edit, a check result and a call that may have written each make the next read a new one.
  for (const between of [{ kind: 'edit' }, command('npm test'), { kind: 'other' }]) assert.equal(reads(read, compaction, between, read), 0);
  assert.equal(reads(read, compaction, { kind: 'edit', failed: true }, read), 1);
  assert.equal(repeatedAfterCompaction([{ kind: 'lookup', key: 'rg x' }, compaction, { kind: 'lookup', key: 'rg x' }]).lookups, 1);
});

test('the last check counts only when nothing may have changed after it', () => {
  const edit = { kind: 'edit' }, run = text => ({ kind: 'command', text });
  for (const [expected, ...actions] of [
    ['none', edit], ['none', run('ls')], ['after', edit, run('npm test')], ['before', run('npm test'), edit],
    ['after', edit, run('cd app && node --test 2>&1 | tail -5')], ['after', edit, run('npm test'), run('git diff --stat')],
    ['unknown', edit, run('npm test'), run('node fix.mjs')], ['unknown', edit, run('npm test && node fix.mjs')], ['unknown', edit, run('npm test'), { kind: 'other' }],
    ['after', edit, run('npm test'), { kind: 'read', key: 'a' }], ['unknown', run('npm test'), { kind: 'edit', failed: true }],
  ]) assert.equal(lastCheck(actions), expected, JSON.stringify(actions));
  const { check } = JSON.parse(fs.readFileSync(new URL('../examples/evals/scenarios.json', import.meta.url), 'utf8')).scenarios.find(entry => entry.id === 'contract-migration');
  assert.equal(lastCheck([edit, run('cd storefront && javac -d /tmp/out src/A.java && java -cp /tmp/out A')], check), 'after');
  assert.equal(lastCheck([edit, run("find storefront/src/main/java -name '*.java' ")], check), 'none');
});

test('both hosts give the order of their calls', t => {
  const root = project(t);
  const item = payload => ({ type: 'response_item', payload });
  const start = [{ type: 'session_meta', payload: { id: 'x', cwd: root } }, { type: 'event_msg', payload: { type: 'task_started' } }];
  const shell = cmd => item({ type: 'function_call', name: 'exec_command', arguments: JSON.stringify({ cmd }) });
  const code = (input, id) => item({ type: 'custom_tool_call', name: 'exec', input, call_id: id });
  const rollout = (...records) => readTranscript(write(root, 'rollout.jsonl', [...start, ...records])).actions;
  // A shell reads an unquoted backslash as an escape, so a Windows path is written with slashes.
  const absolute = path.join(root, 'index.js').split(path.sep).join('/');
  const loop = rollout(shell('cat index.js'), shell('rg -n x src'), { type: 'compacted', payload: {} }, shell(`cat ${absolute}`), code('tools.exec_command({cmd:"rg -n x src"})'));
  assert.deepEqual(repeatedAfterCompaction(loop), { compactions: 1, reads: 1, lookups: 1 });
  const keys = cmd => rollout(shell(cmd)).filter(action => action.kind === 'read').map(action => action.key);
  assert.deepEqual([keys("git log | head -65 && git diff | sed -n '1,5p'"), keys("sed -n '1,5p' index.js"), keys('head -n 5 index.js')], [[], ['sed -n 1,5p index.js'], ['head -n 5 index.js']]);
  assert.equal(lastCheck(rollout(code('tools.apply_patch("x")', 'p'), shell('npm test'))), 'after');
  // One script that edits and checks does not show which came last.
  assert.equal(lastCheck(rollout(code('tools.exec_command({cmd:"npm test"}); tools.apply_patch("x")', 'p'))), 'unknown');
  const rejected = item({ type: 'custom_tool_call_output', call_id: 'p', output: [{ text: 'Script failed: apply_patch verification failed' }] });
  assert.equal(lastCheck(rollout(shell('npm test'), code('tools.apply_patch("x")', 'p'), rejected)), 'unknown');

  const call = (id, name, input) => ({ type: 'assistant', sessionId: 's', cwd: root, message: { id, content: [{ type: 'tool_use', id, name, input }] } });
  const failed = { type: 'user', sessionId: 's', message: { content: [{ type: 'tool_result', tool_use_id: 'e', is_error: true }] } };
  const claude = (...records) => readTranscript(write(root, 's.jsonl', [{ type: 'user', sessionId: 's', cwd: root, message: { content: 'Fix it' } }, ...records])).actions;
  assert.equal(lastCheck(claude(call('e', 'Edit', {}), call('t', 'Bash', { command: 'npm test' }))), 'after');
  assert.equal(lastCheck(claude(call('t', 'Bash', { command: 'npm test' }), call('e', 'Edit', {}))), 'before');
  assert.equal(lastCheck(claude(call('t', 'Bash', { command: 'npm test' }), call('e', 'Edit', {}), failed)), 'unknown');
});
