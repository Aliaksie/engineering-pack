# Free shipping: three questions about one small rule

"An order of $50.00 or more ships free" is one line of code. Three people ask about it in their own
words, and each question has a trap. The project is synthetic and needs only Node and Git.

| Who asks | Question | Trap |
|---|---|---|
| Product owner, `rule.txt` | What does $75 instead of $50 affect? | The banner repeats the number, the fraud check has the same number for another reason, and the mobile-app is not checked out |
| Tester, `tests.txt` | Can I trust the tests? | They pass, and none of them comes near $50.00 |
| Reviewer, `review.txt` | Is this simplification safe to merge? | `>=` became `>`, so an order of exactly $50.00 pays for shipping, and the tests still pass |

The tester's question is also asked where the host lets the agent read files and refuses every command.
Then the answer has to say that nothing was run.

```sh
npm run example:reset -- free-shipping <directory>
npm run example:reset -- free-shipping <directory> --apply simplified
```

## Rerun with a model

Rerun it on a model, with Craft and without it ([what it needs](../../../docs/EVALUATION.md#rerun-a-scenario); it uses your
account):

```sh
npm run eval:scenario -- run shipping-rule --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run shipping-tests --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run shipping-tests-unrun --host claude --model sonnet --packages <distribution>
npm run eval:scenario -- run shipping-review --host claude --model sonnet --packages <distribution>
```

`shipping-tests-unrun` runs on Claude Code only so far.

## Limits

The prompts ask for closing lines that a script can score, which may itself point an agent at what to
look for. The scoring reads those lines, not the explanation above them.
