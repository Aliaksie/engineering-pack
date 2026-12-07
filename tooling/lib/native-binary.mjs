import { existsSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import os from 'node:os';
import path from 'node:path';

const repository = fileURLToPath(new URL('../../', import.meta.url));

// Build one development executable of the workspace once and return its path, unless the
// environment names a built one.
function developmentBinary(env, variable, crate, executable) {
  if (env[variable]) return env[variable];
  const rustup = path.join(os.homedir(), '.cargo', 'bin', `cargo${process.platform === 'win32' ? '.exe' : ''}`);
  const cargo = env.CARGO ?? (spawnSync('cargo', ['--version']).error && existsSync(rustup) ? rustup : 'cargo');
  const build = spawnSync(cargo, ['build', '--locked', '--quiet', '-p', crate, '--bin', executable], { cwd: repository, stdio: 'inherit', shell: false });
  if (build.status !== 0) throw new Error(`Cannot build ${executable} (${build.error?.message ?? `exit ${build.status}`}); install Rust or set ${variable}.`);
  return path.join(env.CARGO_TARGET_DIR ? path.resolve(repository, env.CARGO_TARGET_DIR) : path.join(repository, 'target'), 'debug', `${executable}${process.platform === 'win32' ? '.exe' : ''}`);
}

// Commands and hooks run in the native runtime, `craft`.
export const nativeBinary = (env = process.env) => developmentBinary(env, 'CRAFT_NATIVE_BINARY', 'craft-application', 'craft');

// Decks and diagrams run in `craft-artifacts`, which only the craft-artifacts package ships.
export const artifactsBinary = (env = process.env) => developmentBinary(env, 'CRAFT_ARTIFACTS_BINARY', 'craft-artifacts', 'craft-artifacts');
