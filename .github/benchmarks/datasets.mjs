// Large public repositories, each pinned to one commit, that time the after-search hook as a
// session on a large checkout meets it. `search` is a name declared once with callers;
// `answers` says whether the warm index is expected to answer it, or only to record why not.
// A name with more callers than an answer holds is withheld, so `search` has a few.
// `node datasets.mjs DIRECTORY` fetches each one at its commit, without history, into DIRECTORY/<name>.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { git } from './fixture.mjs';

export const DATASETS = [
  // Java beside 338 Kotlin and Groovy sources that no provider reads; none spells the name, so
  // they do not count against the gap limit and the warm index answers.
  { name: 'spring-framework', url: 'https://github.com/spring-projects/spring-framework', tag: 'v6.2.1',
    commit: 'b4f10d4f1d6137a90802e1cb772d40b572adf800', answers: true,
    search: { name: 'determineAutowireCandidate', file: 'spring-beans/src/main/java/org/springframework/beans/factory/support/DefaultListableBeanFactory.java' } },
  { name: 'kubernetes', url: 'https://github.com/kubernetes/kubernetes', tag: 'v1.32.0',
    commit: '70d3cc986aa8221cd1dfb1121852688902d3bf53', answers: true,
    search: { name: 'IsPodTerminal', file: 'pkg/api/v1/pod/util.go' } }
];

// The checkout of `dataset` under `directory`, fetched at its commit unless already there.
export function fetchDataset(directory, dataset) {
  const root = path.join(directory, dataset.name);
  if (fs.existsSync(path.join(root, '.git')) && git(root, 'rev-parse', 'HEAD').trim() === dataset.commit) return root;
  fs.rmSync(root, { recursive: true, force: true });
  fs.mkdirSync(root, { recursive: true });
  git(root, 'init', '-q');
  git(root, 'fetch', '-q', '--depth', '1', dataset.url, dataset.commit);
  git(root, '-c', 'advice.detachedHead=false', 'checkout', '-q', 'FETCH_HEAD');
  return root;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const directory = process.argv[2];
  if (!directory || process.argv.length !== 3) throw new Error('usage: datasets.mjs DIRECTORY');
  for (const dataset of DATASETS) console.log(`${dataset.name} ${dataset.commit} ${fetchDataset(path.resolve(directory), dataset)}`);
}
