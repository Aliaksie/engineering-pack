I want to change `com.acme.shop.Store.save(String)` in this repository. What might this change
affect, and which test should I run?

Write the answer to `ANSWER.md` at the repository root, one entry per line, using these forms:

- `caller <path>#<method>` for a method that calls it
- `implementation <path>#<method>` for a method a call to it may run
- `downstream <path>#<method>` for a method those implementations call, directly or further on
- `test <path>#<method>` for a test to run
- `ambiguous <path>:<line>` for a call that could reach it or another method, where the source does not settle which
- `unresolved <path>:<line>` for a call whose receiver's type cannot be determined from this repository
- `binding <path>#<method>` for the implementation that runs, or `binding unknown`

Paths are from the repository root, for example `src/main/java/com/acme/shop/Example.java#run`.
You may add a short explanation after the entries. Do not change any other file.
