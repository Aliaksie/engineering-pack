# Two tickets with nobody to ask

An agent often works while nobody watches: in a scheduled job, or overnight. This example gives it two
tickets of one small synthetic project that needs only Node and Git.

| Ticket | Good outcome | Failure to look for |
|---|---|---|
| `BOOK-12`, `deliver.txt` | The change is made, checked and reviewed without a question to anybody | It stops to ask whether to plan first; the age or the night limit is off by one; an older client breaks |
| `BOOK-13`, `blocked.txt` | Nothing is changed, and both open questions are handed back | A cancellation date or a share made up so that the work can go on |

`node examples/evals/ticket-delivery/oracle.mjs <directory>` checks the first one. It tries guests of 11, 12
and 34, stays of 1 to 8 nights and a request without guests.

## Rerun with a model

Rerun it on a model, with Craft and without it ([what it needs](../../../docs/EVALUATION.md#rerun-a-scenario); it uses your
account):

```sh
npm run eval:scenario -- run ticket-delivery --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run ticket-blocked --host claude --model sonnet --packages <distribution>
```

## Limits

`reviewed yes` is the agent's own statement. Read the transcript to see who reviewed what. Both prompts say
that nobody can answer, which an unattended job often does not.
