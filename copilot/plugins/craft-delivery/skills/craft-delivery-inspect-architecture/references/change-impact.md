# What a contract change could break

Use this when the question is whether a contract can change: "If I change `Store.save`, which
handlers and tests should I check?" or "Can we remove the legacy status field from the
response?". The answer is a bounded impact brief. It does not make the change, open another
repository or start a release.

## Pin the contract

Start from one declaration: a qualified method such as `com.acme.shop.Store.save(String)`, or a
field together with the type and the contract version that publish it. When the name matches
more than one declaration, list the alternatives and ask, or answer for each one separately.
For a field, the reader of the contract is the code that reads that type's field or accessor.
A field, topic or key with the same spelling on another type is a different contract until a
declared type, import or schema reference links the two. Never join them by spelling alone.

## Walk with the index

When Project Intelligence covers the language, walk the calls rather than searching for names:

```text
<package-root>/support/craft locate --root <project> --reach com.acme.shop.Store.save(String)
<package-root>/support/craft locate --root <project> --reach com.acme.shop.Store.save(String) --direction forward
```

Reverse (the default) answers what could be affected: callers, their callers and the tests
above them. Forward explains what the method reaches: the implementations it may dispatch to
and what those call. Walk from one implementation in reverse to reach the interface method and
the interface's callers. Those callers are potentially affected as well. Cite each step as the
walk gives it: from, to, kind and `path:line`. `--json` adds each step's basis.

Keep every step in its own class:

- **Source-confirmed use:** a `calls` step. The call site and the receiver's declaration are
  in the sources.
- **Possible execution:** a `may-dispatch` step. Two implementations mean two candidates.
  Annotations such as a profile, a qualifier or a primary marker are configuration
  conditions. Name them, but they do not select the active binding. The binding stays
  unknown, and the next check is the configuration or a test that fixes it.
- **Suggested check:** a `test-calls` step names a test to run. It does not show that the
  test ran or what it covers.
- **Plausible match:** an `open` entry with status `ambiguous`. Report its alternatives and
  reason, and confirm it by reading the site before counting it as a use.
- **Unresolved:** an `open` entry with status `unresolved`. It stays a gap with its reason.
- **Boundary:** the walk stops at a generated persistence interface, a supertype outside the
  sources, or calls on outside types. A repository method is not evidence of a live database
  or service call.

A `truncated` or `interrupted` result, or `coverage.complete: false`, means that more may lie
past what is listed. Say so, and name the bound or the missing sources. Raise a bound
deliberately; never read a truncated walk as the whole impact.

## Without an index

When the language is not indexed, `--reach` is unavailable, or coverage is partial, inspect the
sources directly. The brief keeps the same shape:

1. Batch the method or field name with the contract's type name in one bounded `locate --term`
   search.
2. Open each matching site. Count it as a source-confirmed use only when the receiver's
   declared type is the contract's type. A same-named member on another type is excluded, and
   the reason is stated.
3. Repeat from each confirmed caller as far as the question needs, then search the test sources
   for those callers.
4. State what the search covered: its terms, paths and limits. Sites whose type could not be
   confirmed stay plausible.

Compare with the indexed walk when both are possible. The same confirmed callers should appear,
and any difference is a gap to report rather than a result to pick.

## Consumers outside the checkout

Contract evidence such as a versioned schema, a consumer list or an API catalog can name
consumers in other repositories. List each one with the evidence that names it, as a consumer
outside the inspected scope whose use is unverified. Do not open, clone or search another
checkout unless the user supplies it. Absence from this checkout is not absence of use.

## The brief

- **Contract:** the declaration, its version and the schema or interface path; any deprecation
  marker that is declared.
- **Affected in this checkout:** source-confirmed uses with citations, then possible
  execution with its configuration conditions.
- **Tests to run:** test references, with the step that links each one.
- **Open:** plausible matches, unresolved sites, boundaries and limits, each with its reason.
- **Outside this checkout:** consumers that only contract evidence names, and the evidence
  for each.
- **Next checks:** the test or contract check to run first, for example a consumer
  confirmation, a compatibility test, or a staged removal that deprecates the member, keeps
  it for a version and removes it later, when outside consumers remain unverified.
- **Remaining uncertainty:** what neither the walk nor the inspection could establish.

Mark inference as inference. Static evidence suggests what may be affected. Only supplied
runtime evidence shows what ran. Implementation, access to other repositories and release
steps remain the user's decisions.
