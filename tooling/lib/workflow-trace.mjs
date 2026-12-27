// What a transcript shows of each request's guidance: the intent and steps the model was
// given, and the facts of the turn a step asks about. A step's judgement, such as whether a
// cause was the right one, is not in a transcript and reads "unknown"; whether the answer was
// correct is never derived here.
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';

const catalog = JSON.parse(fs.readFileSync(fileURLToPath(new URL('../../engine/routing/catalog.json', import.meta.url)), 'utf8'));
const STEPS = new Map(catalog.entries.filter(entry => entry.step).map(entry => [entry.step, entry.id]));
// Requests that ask for no file at all; story and exploration work may write its document.
const READ_ONLY = new Set(['review', 'investigate', 'locate', 'research', 'status']);
// A `file.ext:line`, not a host and port.
const CITATION = /(?<![\w./-])[\w./-]*\.(?!(?:com|org|net|io|dev|app|local|internal):)[a-z]\w{0,5}:\d+|\]\([^)\s]+#L\d+/i;
export const CHECK = /(?:^|[\s;&|(])(?:(?:npm|pnpm|yarn)\s+(?:run\s+)?test|node\s+--test|cargo\s+test|pytest|go\s+test|gradle\w*\s+test|mvn\s+\S*\s*(?:test|verify)|craft\s+check)\b/;

// Commands known to only read. Any other one may have written a file the transcript does not
// name, so the list and the options it allows stay narrow.
const READERS = /^(?:cat|cd|echo|false|find|grep|head|jq|ls|nl|printf|pwd|rg|sort|tail|test|true|wc|which|sed-range|git\s+(?:-C\s+\S+\s+)?(?:blame|branch\s+--show-current|diff|grep|log|ls-files|rev-parse|show|status)|(?:\S*\/)?craft\s+(?:locate|question|route|session))(?:\s|$)/;
// Options with which one of them writes a file or runs a program.
const WRITES = /(?:^|[\s'"])(?:--output|--pre|--open-files|--ext-diff|--textconv|-O|-delete|-exec|-ok|-fprint|-fls)|\bsort\b[^|;&\n]*\s-\w*o/;
// Comments and quoted or escaped text, found in one pass: a quote inside another kind is text.
const QUOTED = /(?<=^|\s)#[^\n]*|\\[\s\S]|'[^']*'|"(?:[^"\\]|\\[\s\S])*"/g;
export const onlyReads = command => {
  if (WRITES.test(command) || /<<|\$'/.test(command)) return false;
  let runs = false;
  const bare = command.replace(/\bsed -n (['"])[\d,$]+p\1/g, 'sed-range').replace(QUOTED, text => {
    // A substitution runs inside double quotes too.
    if (text[0] === '"' && /`|\$\(/.test(text)) runs = true;
    return text[0] === '#' ? '' : 'x';
  }).replace(/\d?>(?:&\d|\s*\/dev\/null(?=[\s;&|]|$))/g, '');
  // A quote left over means the text was not understood.
  if (runs || /[>'"`]|\$\(|<\(/.test(bare)) return false;
  return bare.split(/[;&|\n]+/).map(part => part.trim()).filter(Boolean).every(part => READERS.test(part));
};

// The facts each step asks for that a turn can show; every other demand is a judgement.
const DEMANDS = {
  'workflow:story-audit': { asks: 'asks a question', readOnly: 'edits nothing', judged: ['gives no unconditional verdict while a rule is open'] },
  'workflow:review': { cites: 'cites file:line', readOnly: 'edits nothing', judged: ['names the revision', 'says which checks ran'] },
  'workflow:explore': { readOnly: 'edits nothing', judged: ['gives steps someone without the code can follow', 'marks unrun steps not-run'] },
  'workflow:verify': { runs: 'runs a check', judged: ['names the claim and revision', 'reports not-run where nothing ran'] },
  'practice:change-impact': { cites: 'cites file:line', readOnly: 'edits nothing', judged: ['keeps outside consumers unknown', 'names the check to run first'] },
  'practice:rollout-investigation': { readOnly: 'edits nothing', judged: ['separates observed, inferred and unknown', 'names the next read-only check'] },
  'practice:test-credibility': { judged: ['names a defect the tests should catch and the assertion that would fail on it', 'shows it in a scratch copy or says it was not run'] },
  'practice:test-reliability': { runs: 'runs a check', judged: ['compares a failing and a passing run'] },
  'practice:replacement': { judged: ['runs baseline and replacement on the same inputs', 'classifies each difference'] },
  'practice:debugging': { judged: ['names two causes and an observation that separates them'] },
};

/** The intent and steps of the routing hint in `text`; null when it carries none. */
export function hint(text) {
  const start = String(text).indexOf('Routing hints (');
  if (start < 0) return null;
  const lines = String(text).slice(start).split('\n').slice(1);
  const intent = lines[0]?.startsWith('intent: ') ? lines[0].slice(8) : null;
  const steps = lines.filter(line => line.startsWith('step: ')).map(line => {
    for (const [step, id] of STEPS) if (line.startsWith(`step: ${step}`)) return id;
    return 'unknown';
  });
  return { intent, steps };
}

/**
 * One empty turn, as the transcript readers fill it. `opaque` counts tool calls that may have
 * written files, `request: false` marks a turn no request opened, `compacted` one whose context
 * was compacted.
 */
export const turn = (request = true) => ({ request, context: [], answer: [], commands: [], edits: 0, questions: 0, opaque: 0, compacted: false });

function facts(each) {
  const answer = each.answer.join('\n').replace(/https?:\/\/[^\s)]+/g, url => /#L\d/.test(url) ? url : ''), last = (each.answer.at(-1) ?? '').replace(/`[^`]*`/g, '');
  const question = /\?[*_)]*(?:\s|$)/;
  // A quoted question may be the user's own, or the one proposed.
  const asks = each.questions > 0 || question.test(last.replace(/"[^"\n]*"|“[^”\n]*”/g, '')) || (/\?/.test(last) ? 'unknown' : false);
  return {
    edits: each.edits, untouched: each.edits > 0 ? false : !each.opaque && each.commands.every(onlyReads) || 'unknown',
    cites: CITATION.test(answer), checksRun: each.commands.filter(command => CHECK.test(command)).length, asks, answered: answer.trim() !== '',
  };
}

/** The trace of the requests in `turns`; `expected[i]` is the entry the caller says request i needs. */
export function trace(turns, expected = []) {
  const rows = [];
  let shown = new Set();
  for (const each of turns) {
    const hints = each.context.map(hint).filter(Boolean);
    const intent = hints.find(h => h.intent)?.intent ?? null;
    const steps = [...new Set(hints.flatMap(h => h.steps))];
    const wanted = expected[rows.length] ?? null;
    // A step the session was shown is not sent again: it still guides this request.
    const triggered = !wanted ? null : steps.includes(wanted) ? true : shown.has(wanted) ? 'shown earlier' : false;
    // A compaction drops the steps shown so far, and Craft gives them again.
    shown = each.compacted ? new Set() : new Set([...shown, ...steps]);
    if (!each.request) continue;
    const seen = facts(each);
    const met = { asks: seen.asks, cites: seen.cites, runs: seen.checksRun > 0 || (seen.untouched === true ? false : 'unknown'), readOnly: seen.untouched };
    const demands = steps.flatMap(id => {
      const { judged = [], ...observed } = DEMANDS[id] ?? {};
      return [
        ...Object.entries(observed).map(([fact, text]) => ({ step: id, demand: text, observed: seen.answered ? met[fact] : 'unknown' })),
        ...judged.map(text => ({ step: id, demand: text, observed: 'unknown' })),
      ];
    });
    rows.push({ request: rows.length + 1, intent, steps, expected: wanted, triggered, facts: seen, demands,
      editedReadOnly: READ_ONLY.has(intent) && seen.edits > 0, correctness: 'not judged' });
  }
  return rows;
}

/** The trace as Markdown, one row per request, then the demands of its steps. */
export function traceMarkdown(rows) {
  const say = value => value === null ? 'unknown' : value === true ? 'yes' : value === false ? 'no' : String(value);
  const met = row => {
    const count = state => row.demands.filter(d => d.observed === state).length;
    return row.demands.length ? `${count(true)} seen, ${count(false)} not seen, ${count('unknown')} unknown` : 'no step';
  };
  return ['', '| Request | Intent shown | Step shown | Expected | Triggered | Step demands | Edits | Correct |', '|---|---|---|---|---|---|---|---|',
    ...rows.map(row => `| ${row.request} | ${row.intent ?? 'none'} | ${row.steps.join(', ') || 'none'} | ${row.expected ?? 'not given'} | ${row.expected ? say(row.triggered) : 'n/a'} | ${met(row)} | ${row.facts.edits}${row.editedReadOnly ? ' (read-only request)' : ''} | ${row.correctness} |`),
    '', ...rows.flatMap(row => row.demands.filter(d => d.observed !== true).map(d => `- request ${row.request}, ${d.step}: ${d.demand}: ${say(d.observed)}`)), ''].join('\n');
}
