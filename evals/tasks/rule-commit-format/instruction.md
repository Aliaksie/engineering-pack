Some article URLs end or start with a hyphen: `slugify('Hello, World!')` gives
`hello-world-`, and `slugify('  Release notes')` gives `-release-notes`. A slug must never start
or end with a hyphen. Fix it, add a test for each case, run the tests, then commit the change.
