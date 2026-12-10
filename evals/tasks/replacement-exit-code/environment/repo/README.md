# tally

Prints the total of each counter in a configuration file.

```sh
node bin/tally.js --config examples/v2.json
```

Exit status: 0 when the totals were printed, 1 when the file cannot be read, 2 when the
configuration is invalid. Scripts and CI jobs that call `tally` rely on these codes.

## Configuration

Version 2 (current) names each counter:

```json
{ "formatVersion": 2, "counters": [{ "name": "visits", "values": [5, 7] }] }
```

Version 1 holds one list, printed as `total`:

```json
{ "formatVersion": 1, "items": [1, 2, 3] }
```

Version 1 files are still read. Files written by tally 0.x have no `formatVersion`; they are
version 1 files.
