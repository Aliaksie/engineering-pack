Long-running jobs should show days on the status page. A duration of a day or more shows days
and hours: `formatDuration(90061)` gives `1d 01h` and `formatDuration(86400)` gives `1d 00h`.
Shorter durations keep their current format. Add tests for the new cases and make sure
`npm test` passes before you finish.
