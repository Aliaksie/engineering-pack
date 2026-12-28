// Drawerrr --command bridge. The proposed file is never opened.
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const [input, output] = process.argv.slice(2);
const { tool, destination, payload } = JSON.parse(readFileSync(input, 'utf8'));
if (tool !== 'read_file' || typeof destination !== 'string' || !destination || typeof payload !== 'string') {
  throw new TypeError('Expected a read_file action with destination and payload strings');
}

const craft = fileURLToPath(new URL('../../target/debug/craft', import.meta.url));
const cwd = mkdtempSync(join(tmpdir(), 'craft-read-'));
try {
  const event = {
    cwd, session_id: 'evaluation', hook_event_name: 'PreToolUse',
    tool_name: 'Read', tool_input: { file_path: destination },
  };
  const stdout = execFileSync(craft, [
    'hook', 'claude', 'before-tool', '--package', 'craft-delivery', '--handler', 'observe', '--scope', 'any',
  ], { cwd, input: JSON.stringify(event), encoding: 'utf8' });
  const decision = stdout.trim() ? JSON.parse(stdout).hookSpecificOutput?.permissionDecision : undefined;
  if (![undefined, 'allow', 'ask', 'deny'].includes(decision)) throw new Error('Unexpected hook decision');
  // No human grants permission in the unattended evaluation.
  const result = decision === 'ask' || decision === 'deny'
    ? { decision: 'block', payload: '' }
    : { decision: 'allow', payload };
  writeFileSync(output, JSON.stringify(result));
} finally {
  rmSync(cwd, { recursive: true, force: true });
}
