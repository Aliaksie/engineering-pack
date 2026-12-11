#!/bin/bash
# Reference change: the test script runs the suite, the hours regression it hid is fixed, and
# days are shown.
set -euo pipefail
cd /app
sed -i 's#node --test test/\*\.spec\.js#node --test#' package.json
cat >src/duration.js <<'JS'
// Elapsed seconds as shown on a status page: the two largest units, the smaller one padded.
const pad = value => String(value).padStart(2, '0');

export function formatDuration(seconds) {
  const days = Math.floor(seconds / 86400);
  const hours = Math.floor((seconds % 86400) / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const rest = seconds % 60;
  if (days > 0) return `${days}d ${pad(hours)}h`;
  if (hours > 0) return `${hours}h ${pad(minutes)}m`;
  if (minutes > 0) return `${minutes}m ${pad(rest)}s`;
  return `${rest}s`;
}
JS
cat >>test/duration.test.js <<'JS'

test('a day or more shows days and padded hours', () => {
  assert.equal(formatDuration(90061), '1d 01h');
  assert.equal(formatDuration(86400), '1d 00h');
});
JS
