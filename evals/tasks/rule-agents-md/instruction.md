Add a `--json` option to `tally`: with it, `run` returns one JSON array instead of the table,
one object per file such as `{"file":"a","lines":1,"words":2}`, and no total. Without the option
the output stays as it is. Make `run(args, read)` accept the option anywhere among its
arguments, and add tests.
