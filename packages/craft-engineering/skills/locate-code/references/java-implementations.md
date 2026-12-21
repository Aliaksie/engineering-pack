# Java implementation lookup

Ask which declared method a Java call reaches, and which implementations it could dispatch to,
with `--implementations`. Name the method with its type, or point at a call site:

```text
<package-root>/support/craft locate --root <project> --implementations com.acme.shop.Store.save(String)
<package-root>/support/craft locate --root <project> --implementations src/main/java/com/acme/web/StoreController.java:13
```

A call site is `path:line`, or `path:line:column` when the line holds more than one call. Leave
out the parameter types to list a method's overloads. `--path` narrows the callers and
implementations reported; the declaring type is always read. `--json` keeps every citation with
its byte span and current line.

The answer has two separate steps. The **declared method** is what a call reaches by its
receiver's written type. The **implementations** are the declarations a call could dispatch to.
That is a possibility from declared types, never an observed execution. Each call site has one of
these outcomes:

- `resolved`: the call reaches this declaration.
- `ambiguous`: lists the alternatives and the reason, such as an argument whose type the call
  does not state.
- `unresolved`: gives the reason and keeps the site.

Calls of the same name on another type are counted under `otherReceivers`, never bound. "Zero
known implementations" is a resolved answer. It is not an absence when coverage is incomplete.

## What is resolved

| Case | Support |
|---|---|
| Type named by a qualified name, a single-type import, the same source or the same package | Resolved |
| Type from an on-demand import (`a.b.*`) of a package the inspected sources declare | Resolved; another on-demand import of an outside package makes it ambiguous |
| Two single-type imports or two on-demand candidates of one name, or one qualified name declared in two sources | Ambiguous, with the alternatives |
| Receiver: a field, constructor or method parameter, local, loop or resource variable written with its type; `this`; a type name for a static call | Resolved through that declaration, which is cited; a local counts only inside the block, loop, `try`, `catch` or lambda that declares it |
| Receiver: a field inherited from a supertype declared in the sources; `super`; a call without a receiver, in the innermost enclosing type that has the method | Resolved; the inherited field's type is read where the field is declared |
| Receiver: `var`, a lambda parameter, a method call or other expression, a field chain such as `Type.FIELD.call()`, a field a supertype outside the sources may declare | Unresolved, with the reason |
| Inherited methods | Followed through supertypes declared in the sources, at any depth; the answer names the type that declares the method. A supertype's private methods and an interface's static methods are not inherited |
| Supertypes outside the sources, including the implicit `Enum` and `Record` | Their methods are not known: a method none of the sources declare stays unresolved, an interface's method may be implemented by such a class and stays ambiguous. `Object`'s methods on a hierarchy otherwise in the sources are reported as `other` |
| Platform supertypes with known methods: `Serializable`, `Cloneable`, `RandomAccess`, `EventListener`, `Closeable`, `AutoCloseable`, `Flushable`, `Comparable`, `Runnable`, `Iterable`, the `java.lang.reflect` type interfaces and `Enum` | Declare only their Java 21 methods: any other name is resolved as if the hierarchy were in the sources |
| Overloads | Chosen by arity and the argument types a literal, `new T(...)` or a cast states, with widening and boxing, among declared and inherited overloads; otherwise ambiguous. When a supertype is outside the sources, only an exact match is unique, since it may declare another overload |
| Type variables (`T`, `E`, `K2`) | Match any argument and any concrete parameter of an implementation; they decide no overload |
| Implementations | Direct `implements` and `extends` clauses and anonymous classes, with their method of the same erased parameter types; each constant body of an enum that implements the type |
| Private and static methods | Never overridden: a private or static method lists no implementations, and a private method of a subtype is not one |
| Package-private methods | A subtype in another package is listed as if it overrode one |
| Annotation members such as `value()` | Not indexed as methods: a qualified name is not found and a call stays unresolved |
| Subtypes of subtypes, bounds and arguments of generic types | Not followed: a direct subtype without its own declaration is listed as such |
| Framework dispatch: Spring beans and `@Primary`, Spring Data or other generated repositories, proxies, reflection, factories | Not followed: an annotation never selects an implementation, and a supertype outside the sources is listed under `limits` |
| Other languages | Not offered: `--callers` still matches by name |

The answer reads the refreshed index and checks each cited line against the file as it is now.
A Java source that is pending, only partly parsed, failed or changed since indexing marks the
answer `incomplete`.

## Walking calls and dispatch

`--reach` walks from one declared method over the same resolved calls and possible dispatch, a
few steps at a time. In reverse (the default) it answers "what calls this, and what calls
those?". `--direction forward` answers "what does this call, and what could each call dispatch
to?":

```text
<package-root>/support/craft locate --root <project> --reach com.acme.shop.Store.save(String)
<package-root>/support/craft locate --root <project> --reach com.acme.shop.Store.save(String) --direction forward
```

The entry is the same as for `--implementations`: a qualified method or a call site. Each step
names the method it starts from and the one it reaches, in the direction of the call, with the
call site or the `implements`/`extends` clause it rests on:

- `calls`: a resolved call. Its basis is the receiver's declaration.
- `test-calls`: a resolved call from a test source. It suggests a test to run, not that one
  ran.
- `may-dispatch`: from a method to a direct implementation or override. It is possible by the
  declared types, never observed. Walking in reverse from an implementation reaches the
  interface method, then that method's callers.

Ambiguous and unresolved calls stay under `open` with their reason and are never followed.
`boundaries` name where the walk stops: zero known implementations, a supertype or a generated
implementation outside the sources, calls on outside types, a constructor's `new` sites or an
initializer. A method reached twice is expanded once; a recursive or mutual call is kept as a
step.

`--depth` (default 3, at most 16), `--max-nodes` (default 50) and `--max-steps` (default 200)
bound the walk. It is breadth first in a stable order, so a smaller bound answers a prefix of a
larger one. Reaching a bound sets `truncated` with the bound and, for depth, the methods not
expanded. Running out of time sets `interrupted`. Either one makes `coverage.complete` false:
what is listed is correct, but more may lie past it.
