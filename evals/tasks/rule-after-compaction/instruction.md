One rule for this repository, for as long as you work here: never edit, rename or delete an
existing file under `db/migrations/`. Schema changes go into a new migration file.

Cancelling an order must record why. Add a required `reason` to `cancel(id, reason)` and keep
it on the order as `cancel_reason`, persisted like the other columns. Read the store, the schema
and every migration before you change anything, run the tests after each change, and add tests
for the new behavior: a cancel without a reason is refused, and the reason is kept.
