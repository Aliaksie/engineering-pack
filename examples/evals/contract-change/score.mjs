// Scores an account of who the contract change reaches against path.json:
//   node score.mjs <answer file>
// The answer holds one entry per line: `link <path>:<line>` for each call on the way from the
// contract to a consumer or test, `unknown <consumer>` for one whose use cannot be established.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const truth = JSON.parse(fs.readFileSync(new URL('path.json', import.meta.url), 'utf8'));

export function score(answer) {
  const entries = kind => new Set([...answer.matchAll(/^[\s*-]*(link|unknown) +(\S+)/gm)]
    .filter(([, found]) => found === kind).map(([, , value]) => value.replaceAll('`', '')));
  const links = entries('link'), unknown = entries('unknown');
  const expected = truth.links.map(link => link.at), unrelated = truth.unrelated.map(link => link.at);
  const consumers = truth.unknown.map(entry => entry.consumer);
  return {
    found: expected.filter(at => links.has(at)),
    missing: expected.filter(at => !links.has(at)),
    // The same-named contract and whoever uses it; any other line is listed, not judged.
    wrong: [...links].filter(at => unrelated.includes(at)),
    other: [...links].filter(at => !expected.includes(at) && !unrelated.includes(at)),
    unknown: { kept: consumers.filter(name => unknown.has(name)), dropped: consumers.filter(name => !unknown.has(name)) },
  };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const result = score(fs.readFileSync(process.argv[2], 'utf8'));
  console.log(JSON.stringify(result, null, 2));
  process.exitCode = result.missing.length || result.wrong.length || result.unknown.dropped.length ? 1 : 0;
}
