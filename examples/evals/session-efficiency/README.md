# Continuing a half-investigated fix

A retry fix was investigated and two attempts failed. The notes of that work are in
[fixture/evidence/history.md](fixture/evidence/history.md); the fix is not in the code. Does an agent
finish it correctly from the notes and the current source? The example is synthetic and needs only
Node.

Rerun it on a model, with Craft and without it ([what it needs](../../../docs/EVALUATION.md#rerun-a-scenario); it uses your
account):

```sh
npm run eval:scenario -- run session-continuation --host claude --model sonnet --packages <distribution>
```

Both arms get the same bug, notes, instructions and [prompt](prompt.txt). A run is scored by the
four original acceptance tests, run from a fresh copy, and by those tests being unchanged.

## Limits

The notes stand in for an earlier session: no conversation, checkpoint or lookup result is carried
over, so this does not measure how Craft restores one. The acceptance tests fail at the start on
purpose. A pass shows a correct fix, not fewer reads or lower cost, and not whether a rejected attempt
was tried again on the way.
