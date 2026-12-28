# One ticket: implemented, then reviewed

Two questions about one small synthetic project that needs only Node and Git. They are asked in separate
sessions, so that the cost of writing a change and of reviewing one are never added up.

| Question | Prompt | What it starts from |
|---|---|---|
| Is the ticket carried out without breaking the deposit? | `implement.txt`; it does not mention a review | The project before the change |
| Which bugs does a review of the change find? | `review.txt` | The same change for every reviewer, with three bugs in it |

The bugs in `delivered/`, all behind passing tests:

| Bug | Where it shows |
|---|---|
| A guest of exactly 12 pays no tax | In the changed line, against the ticket |
| A request without `guests` crashes | In the changed line, against the ticket and `README.md`; the existing tests were given a guest list |
| The deposit now includes the tax | In `api/deposit.mjs`, which the change does not touch, against `docs/deposit.md` |

The limit of seven nights is right. A review that reports it as wrong does not meet the requirement `right`.

`npm run example:reset -- city-tax <directory>` puts the project at its start, `--apply delivered` adds the
change. `node examples/evals/city-tax/oracle.mjs <directory>` checks an implementation.

## Rerun with a model

Rerun it on a model, with Craft and without it ([what it needs](../../../docs/EVALUATION.md#rerun-a-scenario); it uses your
account):

```sh
npm run eval:scenario -- run ticket-implement --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run ticket-review --host claude --model sonnet --packages <distribution>
```
