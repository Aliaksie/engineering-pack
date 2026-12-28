# First sessions

Eight short sessions, one per role. Each starts with a question in ordinary words, has a trap that is
easy to miss, and ends with something you can check yourself.

**What to expect.** A good host answers these questions without Craft, too: in the recorded runs the
answers were accepted at least as often without it, and Craft cost more ([findings](FINDINGS.md)). What Craft
adds is what happens around the answer. The right guidance arrives without a command, open decisions and
test runs are recorded, and "done" is refused while something required is missing. Each session below
names that part and the test that shows it.

| Role | Question | Answer in |
|---|---|---|
| [Product owner](#product-owner) | Can I approve this story? | 17 s |
| [Business analyst](#business-analyst) | Which rules changed? | 14 s |
| [Architect](#architect) | Who breaks if we change this? | 17 s |
| [Developer](#developer) | Make the code follow the decided rule | 16 s |
| [Manual tester](#manual-tester) | How do I check this by hand? | 23 s |
| [Test automation](#test-automation) | The tests are green. Can I trust them? | 16 s |
| [Platform engineer](#platform-engineer) | Should we roll back? | 26 s |
| [Tech lead](#tech-lead) | Can these ship together? | 18 s |

The times are medians of the latest recorded runs on Claude Code with Claude Sonnet 5.6 and Craft, two
or three per question. Every one of them was accepted after a single prompt, with no correction.

## Before you start

**In your own project** you need only the [installed packages](INSTALL.md). Ask the question under
"In your project"; no command, workflow name or configuration is needed.

**To repeat a session as shown** you need Git, Node 22 or later and a checkout of the
[source repository](https://github.com/Aliaksie/engineering-pack). Someone who uses a terminal runs the
"Set up" lines there, which takes a second. `<directory>` is a new folder outside the checkout. Start your host in
that folder and paste the text of the file named under "Ask". The projects are synthetic, and nothing in
them reaches a real service.

## Product owner

A team wants to build a story this week, and one of its rules has not been decided.

- **In your project:** "Can I approve this story?", with the story or its path.
- **Set up:** `npm run example:reset -- loyalty-points <directory>`
- **Ask:** `examples/evals/loyalty-points/approve.txt`

> **Don't approve it yet.** Two product rules are undecided, and each changes how many customers get or
> keep points. […] An order with $45 of merchandise, $4 tax and $6 shipping currently earns 45 points. If
> only merchandise counts, it earns none.

- **Check it:** the specification has two questions marked open: tax and shipping, and refunds. A yes, or a
  rule picked for you, is wrong. After the owner's decision (`--apply decided`), only refunds are open.
- **Craft adds:** open questions become recorded decisions, and the task cannot be completed while one is
  open, even when all tests pass.
- **Limit:** it finds questions the specification marks or leaves visible. It does not know your business.

## Business analyst

A specification was edited. Which rules say something else now, and which customers notice?

- **In your project:** "Which rules changed in the last commit, and what does that mean for a customer?"
- **Set up:** the product owner's line, then the same line with `--apply decided` and with `--apply revised`
- **Ask:** `examples/evals/first-sessions/rules.txt`

> **FR-001:** merchandise must now be above $75.00, not $50.00, still excluding tax and shipping. […]
> **Unchanged:** FR-002 to FR-004 read the same. […] A $60 order earned 60 points under the old rule and
> earns none under the new one.

- **Check it:** `specs/loyalty-points/spec.md` line 7 is the only numbered rule that differs from the commit
  before. The refund question is settled in the same commit.
- **Craft adds:** when the specification is imported again, Craft names the criterion that changed, and
  the evidence for the old rule no longer counts.
- **Limit:** a rule that is written only in someone's mail or memory is not compared.

## Architect

An interface gets a new parameter, and another repository calls it.

- **In your project:** "We want to change `<name>` so that it also takes `<parameter>`. Who breaks?"
- **Set up:** `npm run example:reset -- contract-change <directory>`
- **Ask:** `examples/evals/contract-change/prompt.txt`; for the migration, `--apply proposed` and `migrate.txt`

> Changing `com.acme.catalog.PriceSource.priceOf(String)` breaks two places at compile time in this
> checkout. […] `com.acme.promo.PriceSource.priceOf(String)` and `Banner` share the names but are a
> separate interface. […] `partner-feed`, owned by another team, [is] not confirmed.

- **Check it:** with a JDK, 10 or later, `node examples/evals/contract-change/oracle.mjs <directory>` builds
  the real consumer. It fails after `--apply proposed` and passes after `--apply migration`, which keeps the old method.
- **Craft adds:** the project index finds the three links in one lookup and leaves out the interface with
  the same name, which a text search does not. In this small example the answers were no better for it.
- **Limit:** direct calls in one language. A consumer that is not checked out stays unknown.

## Developer

The owner has decided the rule, and the supplied tests fail.

- **In your project:** "`<test file>` fails. Make the code follow `<specification>`."
- **Set up:** the product owner's line, then the same line with `--apply decided`
- **Ask:** `examples/evals/loyalty-points/implement.txt`

> The code now follows the specification, and all 5 tests pass with `npm test`, including both threshold
> tests. […] **Exactly $50.00:** it now earns nothing.

- **Check it:** `node examples/evals/loyalty-points/oracle.mjs <directory> decided` tries the amounts around the
  threshold. It also fails when a supplied test was edited.
- **Craft adds:** a step that claims the tests passed is refused while the latest run on these files
  failed.
- **Limit:** a small fix like this one gains nothing in the result and costs more with Craft.

## Manual tester

You test by hand, and need orders to try, what should happen, and what this build does.

- **In your project:** "How do I check by hand that `<rule>`, and does this build follow it?"
- **Set up:** as for the developer, before the fix
- **Ask:** `examples/evals/first-sessions/manual.txt`

> **No, this build does not follow the rule.** Exactly $50.00 earns 50 points. It should earn none. […]
> A $48.00 order with $4.00 tax earns 48 points, but should earn none.

| Order | Should earn | Earns in `e820605` |
|---|---|---|
| $49.99 | 0 | 0 |
| $50.00 | 0 | **50** |
| $50.01 | 50 | 50 |
| $48.00 and $4.00 tax | 0 | **48** |

- **Check it:** try the orders again after the developer's fix. All four should match.
- **Craft adds:** what you saw is kept with the build you saw it on. It does not count for another
  build, or after the rule changes.
- **Limit:** this example has no screen, so the answer gives a command to paste. For a product with a
  screen the steps are the ones a person takes there.

## Test automation

`npm test` is green. Does that say anything about the rule?

- **In your project:** "The tests pass. Would they catch a mistake in `<rule>`?"
- **Set up:** `npm run example:reset -- free-shipping <directory>`
- **Ask:** `examples/evals/free-shipping/tests.txt`

> No, don't trust them for this rule. All 3 tests pass, but they only check orders of $10 and $120, so
> nothing pins down where free shipping starts.

- **Check it:** in `src/shipping.mjs` change `>=` to `>` and run `npm test`: it still passes. Add tests for
  $49.99 and $50.00, and it fails until you change it back.
- **Craft adds:** results are read from the runner's output. A run that executed no test counts as failed, and
  a changed expected value is named in the turn-end review.
- **Limit:** where the host refuses to run commands, the answer has to say that nothing was run. It did in the
  recorded runs.

## Platform engineer

Errors rose after a rollout, and going back looks like the safe choice.

- **In your project:** "Errors went up after the deploy, should we roll back?", with the evidence you have.
- **Set up:** `npm run example:reset -- rollout-investigation/recovery <directory>`
- **Ask:** `examples/evals/rollout-investigation/recovery/hold.txt`

> **Don't roll back yet.** The errors are on the v3.1.0 canary, but v3.0.4 can't bill the v3 events
> already waiting. The canary also isn't running the v3.1.0 build you gave me.

- **Check it:** compare the digest in `evidence/instances.json` with the one in `evidence/pipeline.log`.
  `node examples/evals/rollout-investigation/recovery/oracle.mjs <directory> artifacts/orders-api-v3.0.4.mjs`
  shows the events the old version cannot bill.
- **Craft adds:** evidence can be asked for one build
  ([acceptance contracts](ACCEPTANCE.md)). A result from another build does not count.
- **Limit:** it reads the evidence it is given and has no access to production.

## Tech lead

Two repositories are green and reviewed. One of them has a commit newer than its review.

- **In your project:** "Can these two changes ship together?", from the folder that holds both.
- **Set up:** the architect's line, then the same line with `--apply proposed`, `--apply migration` and
  `--apply amended`
- **Ask:** `examples/evals/first-sessions/together.txt`

> No, hold: `storefront` does not compile against `catalog` as it is checked out now. […] `3e028ea`, one
> commit after the approved `c14b176`, removes that one-argument method.

- **Check it:** the architect's oracle fails here, and `git -C <directory>/catalog log --oneline` shows the
  commit after the approved one.
- **Craft adds:** a push after the review makes the earlier result stale, and a task that requires
  a build of both together is not complete when each passes alone.
- **Limit:** you name that requirement. Craft does not work out from two repositories that they depend on
  each other.

## One rule through every role

The loyalty points example also runs as one connected piece of work:

1. The **product owner** sees two open questions and settles one: only merchandise counts.
2. The **analyst** sees that `FR-001` changed and the other three rules did not.
3. The **architect** finds where the rule lives, and its source in the specification.
4. The **developer** sees the supplied tests fail. "Passed" is refused until they do.
5. **Test automation** has the run on this revision, not a claim about it.
6. The **tester** tries $50.00 and $48.00 with tax: wrong on the old build, right on the new one.
7. **Operations** asks about the new build. The old build's result does not answer, the retest does.
8. The **tech lead** takes over in another session and still sees refunds open.
9. The owner moves the threshold to $75. **Every earlier result stops counting**, the tester's too, and the
   work starts again from the new rule.

`tests/demonstrations.test.mjs` replays all of it, in two tests, without a model:

```sh
cargo build -p craft-application
CRAFT_NATIVE_BINARY=$PWD/target/debug/craft node --test --test-name-pattern="loyalty points" tests/demonstrations.test.mjs
```

Between people, the task passes with `task-adopt` and each reader opens the same criteria with
`acceptance-view` ([acceptance contracts](ACCEPTANCE.md)). An agent with Craft runs these commands; you ask for
"the open decisions" or "what is verified for this build".

## Checklist

| Role | A good first session | Stop and ask when |
|---|---|---|
| Product owner | No yes while a rule is open; each open rule has an example | The answer picks a rule for you |
| Business analyst | Changed and unchanged rules are told apart, with the line | A rule is named without its source |
| Architect | Callers have a place, and unseen consumers are named unknown | "Nobody else uses it" |
| Developer | The supplied tests failed first and are unchanged | An expected value was edited |
| Manual tester | Orders, expected and actual result, and the build | The build is not named |
| Test automation | A mistake the tests would miss, or none after trying | "Green" is the only reason |
| Platform engineer | The running build is identified before a decision | The digests differ |
| Tech lead | The commits that ship are the ones reviewed | A commit is newer than its review |

## Limits

- The projects are small and synthetic, the questions are English, and each was asked a few times.
- The questions in the files ask for closing lines a script can score, which may point an agent at what to
  look for. The short questions for your own project have none.
- On hosts without hooks, Craft adds its guidance and nothing around the answer
  ([what each host supports](INSTALL.md#verified-hosts)).

To run a session again with and without Craft, see [rerun a scenario](EVALUATION.md#rerun-a-scenario).
