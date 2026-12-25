// Puts a demonstration from examples/evals at its pinned starting state in a directory outside
// this checkout, and applies its later steps there:
//   npm run example:reset -- <example> <directory>                  start again
//   npm run example:reset -- <example> <directory> --apply <step>   commit one later step
// `steps.json` lists the steps. Each is a folder laid over the working copy and committed with
// a fixed author and date; `start` pins the commits the first step makes on every machine.
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const checkout = fileURLToPath(new URL('../', import.meta.url));
const examples = path.join(checkout, 'examples', 'evals');
const MARKER = 'craft-example';

function git(directory, ...args) {
  // Settings of this machine that would change a commit's bytes or ask for anything.
  const settings = ['core.hooksPath=/dev/null', 'core.autocrlf=false', 'core.fileMode=false', 'commit.gpgsign=false',
    'user.name=Craft example', 'user.email=example@example.test', 'init.defaultBranch=main', 'init.defaultObjectFormat=sha1'];
  const env = { ...process.env, GIT_AUTHOR_DATE: '2026-12-01T00:00:00Z', GIT_COMMITTER_DATE: '2026-12-01T00:00:00Z' };
  for (const name of ['GIT_DIR', 'GIT_WORK_TREE', 'GIT_INDEX_FILE']) delete env[name];
  const child = spawnSync('git', ['-C', directory, ...settings.flatMap(value => ['-c', value]), ...args], { encoding: 'utf8', env });
  if (child.status !== 0) throw new Error(`git ${args[0]} failed in ${directory}: ${child.stderr.trim()}`);
  return child.stdout.trim();
}

// Every file of a folder, as paths below it.
const files = folder => fs.readdirSync(folder, { recursive: true }).filter(name => fs.statSync(path.join(folder, name)).isFile());

function plan(example) {
  const folder = path.join(examples, example);
  const steps = path.join(folder, 'steps.json');
  if (path.relative(examples, folder).startsWith('..') || !fs.existsSync(steps)) throw new Error(`no demonstration named ${example}`);
  return { folder, ...JSON.parse(fs.readFileSync(steps, 'utf8')) };
}

// Lays a step over the working copy and commits exactly its files in each repository it touches.
function commit(target, { folder, repositories }, { id, message }) {
  const heads = {};
  for (const repository of repositories) {
    const source = path.join(folder, id, repository);
    if (!fs.existsSync(source)) continue;
    const directory = path.join(target, repository);
    fs.cpSync(source, directory, { recursive: true });
    const paths = files(source);
    git(directory, 'add', '--', ...paths);
    git(directory, 'commit', '-qm', message, '--', ...paths);
    heads[repository] = git(directory, 'rev-parse', 'HEAD');
  }
  return heads;
}

const markerOf = (target, { repositories }) => path.join(target, repositories[0], '.git', MARKER);

export function resetExample(example, directory) {
  const demonstration = plan(example), target = path.resolve(directory);
  const inside = path.relative(checkout, target);
  if (!inside.startsWith('..') && !path.isAbsolute(inside)) throw new Error('choose a directory outside this checkout: the answers are in it');
  const marker = markerOf(target, demonstration);
  if (fs.existsSync(target) && fs.readdirSync(target).length) {
    // Only a directory this command made for the same example is emptied.
    if (!fs.existsSync(marker) || fs.readFileSync(marker, 'utf8') !== example) throw new Error(`${target} is not empty and holds no copy of ${example}`);
    fs.rmSync(target, { recursive: true });
  }
  for (const repository of demonstration.repositories) {
    fs.mkdirSync(path.join(target, repository), { recursive: true });
    git(path.join(target, repository), 'init', '-q', '--template=');
  }
  fs.writeFileSync(marker, example);
  const heads = commit(target, demonstration, demonstration.steps[0]);
  // Results are compared against these commits, so another starting state is an error.
  for (const [repository, head] of Object.entries(heads)) {
    if (demonstration.start[repository] !== head) throw new Error(`${example} starts ${repository} at ${head}, steps.json pins ${demonstration.start[repository]}`);
  }
  return { step: demonstration.steps[0].id, heads };
}

export function applyStep(example, directory, id) {
  const demonstration = plan(example), target = path.resolve(directory);
  const step = demonstration.steps.slice(1).find(candidate => candidate.id === id);
  if (!step) throw new Error(`${example} has these steps: ${demonstration.steps.slice(1).map(candidate => candidate.id).join(', ')}`);
  const marker = markerOf(target, demonstration);
  if (!fs.existsSync(marker) || fs.readFileSync(marker, 'utf8') !== example) throw new Error(`${target} holds no copy of ${example}`);
  return { step: id, heads: commit(target, demonstration, step) };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [example, directory, option, step, ...rest] = process.argv.slice(2);
  try {
    if (!directory || rest.length || (option !== undefined && (option !== '--apply' || !step))) {
      throw new Error('usage: npm run example:reset -- <example> <directory> [--apply <step>]');
    }
    const result = step ? applyStep(example, directory, step) : resetExample(example, directory);
    console.log(`${example}: ${result.step}`);
    for (const [repository, head] of Object.entries(result.heads)) console.log(`${path.join(directory, repository)} at ${head}`);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 2;
  }
}
