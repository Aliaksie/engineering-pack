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
| Receiver: `var`, a lambda parameter, a method call or other expression, `super`, a field chain such as `Type.FIELD.call()`, an inherited field | Unresolved, with the reason |
| Overloads | Chosen by arity and the argument types a literal, `new T(...)` or a cast states, with widening and boxing; otherwise ambiguous. When the receiver's type has a supertype, only an exact match is unique, since the supertype may declare another overload |
| Type variables (`T`, `E`, `K2`) | Match any argument and any concrete parameter of an implementation; they decide no overload |
| Implementations | Direct `implements` and `extends` clauses and anonymous classes, with their method of the same erased parameter types; each constant body of an enum that implements the type |
| Private and static methods | Never overridden: a private or static method lists no implementations, and a private method of a subtype is not one |
| Package-private methods | A subtype in another package is listed as if it overrode one |
| Annotation members such as `value()` | Not indexed as methods: a qualified name is not found and a call stays unresolved |
| Subtypes of subtypes, inherited method bodies, bounds and arguments of generic types | Not followed: a direct subtype without its own declaration is listed as such |
| Framework dispatch: Spring beans and `@Primary`, Spring Data or other generated repositories, proxies, reflection, factories | Not followed: an annotation never selects an implementation, and a supertype outside the sources is listed under `limits` |
| Other languages | Not offered: `--callers` still matches by name |

The answer reads the refreshed index and checks each cited line against the file as it is now.
A Java source that is pending, only partly parsed, failed or changed since indexing marks the
answer `incomplete`.
