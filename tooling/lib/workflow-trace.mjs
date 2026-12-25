// What a transcript shows of each request's guidance: the intent and steps the model was
// given, and the facts of the turn a step asks about. A step's judgement, such as whether a
// cause was the right one, is not in a transcript and reads "unknown"; whether the answer was
// correct is never derived here.
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';

const catalog = JSON.parse(fs.readFileSync(fileURLToPath(new URL('../../engine/routing/catalog.json', import.meta.url)), 'utf8'));
const STEPS = new Map(catalog.entries.filter(entry => entry.step).map(entry => [entry.step, entry.id]));
// Requests whose guidance changes nothing; `implement` and test work may write files.
const READ_ONLY = new Set(['story', 'review', 'investigate', 'explore', 'locate', 'research', 'status']);
const CITATION = /[\w./-]+\.[a-z]\w{0,5}:\d+|\]\([^)\s]+#L\d+/i;
const CHECK = /(?:^|[\s;&|(])(?:(?:npm|pnpm|yarn)\s+(?:run\s+)?test|node\s+--test|cargo\s+test|pytest|go\s+test|gradle\w*\s+test|mvn\s+\S*\s*(?:test|verify)|craft\s+check)\b/;

// Commands that only read. Any other one may have written a file the transcript does not name.
const READERS = /^(?:\w+=\S*\s+)*(?:cat|cd|echo|false|file|find|grep|head|jq|ls|nl|printf|pwd|rg|sort|tail|test|true|uniq|wc|which|sed\s+-n|git\s+(?:-C\s+\S+\s+)?(?:blame|branch\s+--show-current|diff|grep|log|ls-files|rev-parse|show|status)|(?:\S*\/)?craft\s+(?:locate|question|route|session))(?:\s|$)/;
const reads = command => {
  const plain = command.replace(/'[^']*'|"(?:[^"\\]|\\.)*"/g, 'x').replace(/\d?>(?:&\d|\s*\/dev\/null)/g, '');
  return !plain.includes('>') && !/\s-(?:delete|exec\w*)\b/.test(plain)
    && plain.split(/[;&|\n]+/).map(part => part.trim()).filter(Boolean).every(part => READERS.test(part));
};

// The facts each step asks for that a turn can show; every other demand is a judgement.
const DEMANDS = {
  'workflow:story-audit': { asks: 'asks about what is undecided', readOnly: 'edits nothing', judged: ['gives no unconditional verdict while a rule is open'] },
  'workflow:review': { cites: 'cites file:line', readOnly: 'edits nothing', judged: ['names the revision', 'says which checks ran'] },
  'workflow:explore': { readOnly: 'edits nothing', judged: ['gives steps someone without the code can follow', 'marks unrun steps not-run'] },
  'workflow:verify': { runs: 'runs a check', judged: ['names the claim and revision', 'reports not-run where nothing ran'] },
  'practice:change-impact': { cites: 'cites file:line', readOnly: 'edits nothing', judged: ['keeps outside consumers unknown', 'names the check to run first'] },
  'practice:rollout-investigation': { readOnly: 'edits nothing', judged: ['separates observed, inferred and unknown', 'names the next read-only check'] },
  'practice:test-credibility': { cites: 'cites file:line', judged: ['names a defect the tests should catch'] },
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

/** One empty turn, as the transcript readers fill it. */
export const turn = () => ({ context: [], answer: [], commands: [], edits: 0, asked: 0 });

/** The trace of `turns`; `expected[i]` is the catalog entry the caller says turn i needs. */
export function trace(turns, expected = []) {
  const shown = new Set();
  return turns.map((each, index) => {
    const hints = each.context.map(hint).filter(Boolean);
    const intent = hints.find(h => h.intent)?.intent ?? null;
    const steps = [...new Set(hints.flatMap(h => h.steps))];
    const wanted = expected[index] ?? null;
    // A step the session was shown is not sent again: it still guides this request.
    const triggered = !wanted ? null : steps.includes(wanted) ? true : shown.has(wanted) ? 'shown earlier' : false;
    for (const step of steps) shown.add(step);
    const answer = each.answer.join('\n');
    const facts = {
      edits: each.edits, cites: CITATION.test(answer), checksRun: each.commands.filter(command => CHECK.test(command)).length,
      // A question in the last message, or one put through the host's own tool.
      asks: each.asked > 0 || /\?[*_)"'”’]*(?:\s|$)/.test((each.answer.at(-1) ?? '').replace(/`[^`]*`/g, '')), answered: answer.trim() !== '',
    };
    const demands = steps.flatMap(id => {
      const { judged = [], ...observed } = DEMANDS[id] ?? {};
      const untouched = facts.edits > 0 ? false : each.commands.every(reads) || 'unknown';
      const met = { asks: facts.asks, cites: facts.cites, runs: facts.checksRun > 0, readOnly: untouched };
      return [
        ...Object.entries(observed).map(([fact, text]) => ({ step: id, demand: text, observed: facts.answered ? met[fact] : 'unknown' })),
        ...judged.map(text => ({ step: id, demand: text, observed: 'unknown' })),
      ];
    });
    return {
      request: index + 1, intent, steps, expected: wanted,
      triggered,
      facts, demands,
      editedReadOnly: READ_ONLY.has(intent) && facts.edits > 0,
      correctness: 'not judged',
    };
  });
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
