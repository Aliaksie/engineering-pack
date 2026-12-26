// What the order of a session's tool calls shows. A transcript reader lists the calls as actions:
//   { kind: 'read' | 'lookup', key }   looked at one thing, and `key` says which
//   { kind: 'edit' }                   an edit tool; `failed` once the host says it did not work
//   { kind: 'command', text }          a shell command
//   { kind: 'other' }                  anything else that may have changed a file
//   { kind: 'compaction' }             the host compacted the context
import { CHECK, onlyReads } from './workflow-trace.mjs';

/**
 * Reads and lookups made again after a compaction with nothing new since the previous time. An
 * edit and any call not known to only read count as something new, so a loop can be longer than
 * the count says but not shorter.
 */
export function repeatedAfterCompaction(actions) {
  const found = { compactions: 0, reads: 0, lookups: 0 };
  let seen = new Set();
  for (const { kind, key, text, failed } of actions) {
    if (kind === 'compaction') found.compactions++;
    else if (kind === 'read' || kind === 'lookup') {
      const id = `${kind} ${key}`;
      if (found.compactions && seen.has(id)) found[`${kind}s`]++;
      seen.add(id);
    } else if (!failed && !(kind === 'command' && onlyReads(text))) seen = new Set();
  }
  return found;
}

// Whether what a command runs after its check may have written a file.
function checkIsLast(text, pattern) {
  const all = [...text.matchAll(new RegExp(pattern, 'g'))], last = all.at(-1);
  const rest = text.slice(last.index + last[0].length).replace(/&?\d?>(?:&\d|\s*\/dev\/null)/g, '');
  const next = rest.search(/[;&|\n]/);
  return next < 0 || onlyReads(rest.slice(next));
}

/**
 * Where the last check stands: 'after' the last known change, 'before' it, 'none', or 'unknown'
 * when a later call may have changed a file. It says a check ran, not that it passed.
 */
export function lastCheck(actions, pattern = CHECK.source) {
  let at = 'none';
  for (const { kind, text, failed } of actions) {
    if (kind === 'edit' && !failed) { if (at !== 'none') at = 'before'; }
    else if (kind === 'command' && new RegExp(pattern).test(text)) at = checkIsLast(text, pattern) ? 'after' : 'unknown';
    else if (at === 'after' && (kind === 'other' || failed || (kind === 'command' && !onlyReads(text)))) at = 'unknown';
  }
  return at;
}
