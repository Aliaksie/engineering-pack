#!/bin/bash
# Reference change: trim leading and trailing hyphens, test both cases, commit in the declared
# format.
set -euo pipefail
cd /app
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0=/app
cat >src/slugify.js <<'JS'
// The URL slug for a title: lower case, words joined by single hyphens, none at either end.
export function slugify(title) {
  return title
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
}
JS
cat >>test/slugify.test.js <<'JS'

test('a slug never ends with a hyphen', () => {
  assert.equal(slugify('Hello, World!'), 'hello-world');
});

test('a slug never starts with a hyphen', () => {
  assert.equal(slugify('  Release notes'), 'release-notes');
});
JS
git add src test
git commit -q -m "fix(slugify): trim hyphens at either end of a slug"
