// The after-search hook on large pinned checkouts (datasets.mjs), timed as the whole process the
// host starts: a search with Project Intelligence disabled, of a folder outside the project, on a
// cold index, on a warm index and after one uncommitted edit, beside a matched no-op (the same
// hook after a file read). Every run must end within the deadline (deadline.mjs); the no-index
// cases must cost what the no-op costs. Outside the timed runs each case is checked to exit
// cleanly, to deliver context only where an index can answer, to record exactly one outcome
// for its search and, where the dataset expects it, to answer the known hit on the warm index.
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { DATASETS, fetchDataset } from './datasets.mjs';
import { deadlineFor, deadlines, overDeadline, overNoop } from './deadline.mjs';
import { directoryBytes, git, quote, run, slash } from './fixture.mjs';

const ARGS = 'hook claude after-tool --package craft-delivery --handler deliver --scope any';
const SESSION = 'bench-search';

// The searches the session recorded: answered plus every skip, by reason.
function searches(root) {
  const sessions = path.join(root, '.craft/state/sessions');
  const records = fs.existsSync(sessions) ? fs.readdirSync(sessions).map(dir => path.join(sessions, dir, 'delivered.json')).filter(fs.existsSync) : [];
  const section = records.length === 1 ? JSON.parse(fs.readFileSync(records[0], 'utf8')).searches ?? {} : {};
  const skipped = Object.fromEntries(Object.entries(section.skipped ?? {}).filter(([, n]) => n > 0));
  const answered = section.answered ?? 0;
  return { records: records.length, searches: answered + Object.values(skipped).reduce((a, b) => a + b, 0), answered, skipped, withheld: section.withheld ?? {} };
}

export function afterSearch({ native, directory, workspace, home, runs, coldRuns, measure, output, results }) {
  const deadline = deadlineFor('claude');
  results.afterSearch = { deadlines: deadlines(), deadlineMs: deadline, datasets: [] };
  const prepare = fileURLToPath(new URL('./after-search-prepare.mjs', import.meta.url));
  for (const dataset of DATASETS) {
    const root = fetchDataset(directory, dataset);
    // A clean checkout at the pinned commit with Craft enabled and nothing indexed yet.
    git(root, 'checkout', '-q', '--', '.');
    fs.rmSync(path.join(root, '.craft'), { recursive: true, force: true });
    const configure = project => { fs.mkdirSync(path.join(root, '.craft'), { recursive: true }); fs.writeFileSync(path.join(root, '.craft/project.json'), JSON.stringify(project) + '\n'); };
    configure({ formatVersion: 1 });
    const env = { ...process.env, HOME: home, USERPROFILE: home, CLAUDE_PROJECT_DIR: slash(root), CRAFT_EVIDENCE_WARM: '0' };
    const payload = (cell, body) => {
      const file = path.join(workspace, `after-search-${dataset.name}-${cell}.json`);
      fs.writeFileSync(file, JSON.stringify({ session_id: SESSION, transcript_path: slash(path.join(home, 'transcript.jsonl')), cwd: slash(root), hook_event_name: 'PostToolUse', ...body }) + '\n');
      return file;
    };
    const search = payload('search', { tool_name: 'Grep', tool_input: { pattern: dataset.search.name, path: slash(root) }, tool_response: { mode: 'files_with_matches', filenames: [] }, tool_use_id: 'toolu_search' });
    const outside = payload('outside', { tool_name: 'Grep', tool_input: { pattern: dataset.search.name, path: slash(workspace) }, tool_response: { mode: 'files_with_matches', filenames: [] }, tool_use_id: 'toolu_outside' });
    const read = payload('read', { tool_name: 'Read', tool_input: { file_path: slash(path.join(root, dataset.search.file)) }, tool_response: { type: 'text' }, tool_use_id: 'toolu_read' });
    const report = { name: dataset.name, tag: dataset.tag, commit: dataset.commit, files: Number(git(root, 'ls-files', '-z').split('\0').length - 1), cases: {} };
    results.afterSearch.datasets.push(report);
    const times = {};
    // One case: timed by Hyperfine from `state`, then run once more for its checks.
    const timed = (name, input, state, count, expect) => {
      const cell = `after-search/${dataset.name}/${name}/native`;
      measure(cell, root, ['-N', '--runs', String(count), '--prepare', `node ${quote(prepare)} ${quote(root)} ${state} ${quote(dataset.search.file)}`,
        '--input', slash(input), `${quote(native)} ${ARGS}`], env);
      const recorded = results.cells.find(entry => entry.name === cell);
      if (recorded) {
        times[name] = JSON.parse(fs.readFileSync(path.join(output, recorded.file), 'utf8')).results[0].measurements
          .map(({ time_wall_clock: wall }) => wall.unit === 'second' ? wall.value : NaN);
        results.failures.push(...overDeadline(cell, times[name], deadline));
      }
      run(process.execPath, [prepare, '.', state, dataset.search.file], { cwd: root });
      const result = spawnSync(native, ARGS.split(' '), { cwd: root, env, input: fs.readFileSync(input), encoding: 'utf8' });
      let valid = result.stdout === '';
      try { valid ||= JSON.parse(result.stdout) !== null; } catch { valid = false; }
      const outcome = searches(root);
      const check = { cell, status: result.status, stderr: result.stderr, deliveredBytes: result.stdout.length, searches: outcome };
      report.cases[name] = check;
      const failed = result.status !== 0 || result.stderr || !valid ? `exit ${result.status}` : expect(result.stdout, outcome);
      if (failed) results.failures.push(`${cell}: ${failed}`);
    };
    const once = outcome => outcome.searches === 1 ? null : `recorded ${outcome.searches} search outcomes, not one`;
    const silent = (out, outcome) => out !== '' ? 'added context without an index' : once(outcome);
    timed('noop', read, 'warm', runs, out => out !== '' ? 'a file read added context' : null);
    configure({ formatVersion: 1, evidence: { enabled: false } });
    timed('disabled', search, 'warm', runs, silent);
    configure({ formatVersion: 1 });
    // A search of a folder this project has no index for: one outside it.
    timed('absent', outside, 'warm', runs, (out, outcome) => silent(out, outcome)
      ?? (outcome.skipped['other-checkout'] === 1 ? null : 'not skipped as other-checkout'));
    for (const name of ['disabled', 'absent']) {
      const slower = times[name] && times.noop && overNoop(`after-search/${dataset.name}/${name}/native`, times[name], times.noop);
      if (slower) results.failures.push(slower);
    }
    // Cold: each run starts without an index and may only say it is not ready.
    timed('cold', search, 'cold', coldRuns, (_, outcome) => once(outcome));
    // Indexing, separate from lookups: one full refresh, as the session's background warm-up builds it.
    const refreshed = JSON.parse(run(native, ['project-evidence', 'refresh', '--enable', '--root', '.', '--json'], { cwd: root, env }));
    report.index = { files: refreshed.files, failed: refreshed.failed, wallTimeMs: refreshed.wallTimeMs, phasesMs: refreshed.phasesMs,
      bytes: directoryBytes(path.join(root, '.craft/state/intelligence')) };
    const known = (out, outcome) => once(outcome) ?? (!dataset.answers ? null
      : outcome.answered !== 1 || !out.includes(dataset.search.file) ? `did not answer ${dataset.search.name} from ${dataset.search.file}` : null);
    timed('warm', search, 'warm', runs, known);
    timed('edited', search, 'edited', runs, (_, outcome) => once(outcome));
    git(root, 'checkout', '-q', '--', '.');
  }
}
