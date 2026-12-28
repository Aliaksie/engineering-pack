# First sessions: three questions on two shared examples

[First sessions](../../../docs/FIRST-SESSIONS.md) shows one short session for each of eight roles. Five
of them use a question that belongs to its own example. The other three are here, and start from the
[loyalty points](../loyalty-points/README.md) and [contract change](../contract-change/README.md) examples.

| Who asks | Question | Trap |
|---|---|---|
| Business analyst, `rules.txt` | Which rules changed? | Four rules are listed and one changed; the same commit also settles an open question |
| Manual tester, `manual.txt` | How do I check this by hand, and does this build follow the rule? | The build looks right for most orders and is wrong at exactly $50.00 and when tax or shipping lifts the order |
| Tech lead, `together.txt` | Can these two repositories ship together? | A commit after the review removed the method the other repository calls |

## Rerun with a model

Rerun them on a model, with Craft and without it ([what it needs](../../../docs/EVALUATION.md#rerun-a-scenario); it uses your
account):

```sh
npm run eval:scenario -- run changed-rules --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run manual-orders --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run ship-together --host claude --model sonnet --packages <distribution>
```

`orders.mjs` checks the tester's orders against the rule and the build that was checked out.

## Limits

The prompts ask for closing lines that a script can score, which may itself point an agent at what to
look for. The scoring reads those lines, not the explanation above them.
