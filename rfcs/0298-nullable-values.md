# RFC 0298 · Nullable values and safe navigation

**Status** Implemented
**Opened** 2026-12-22
**Related work** [Generic data](0004-generic-data.md), [Union types](0007-union-dispatch.md), [Python primitives](0009-python-primitives.md), [Failure propagation](0299-failure-propagation.md)

## Problem

Python callers use a single `None` value. Goo has required a different
wrapper for missing list items and another type for a function with no
useful result. Passing optional data between these APIs requires manual
conversions and makes the meaning of `Some(None)` surprising.

## Guide

```rust
struct User { name: str }

fn size(user: User?) -> int? {
  let name = user!.name;
  int(name.len())
}

fn main() {
  let guest: Option<User> = User { name: "Mina" };
  let absent: User | None = None;
  println(guest?.name, absent?.name);
  println(size(guest), size(absent));
  println(Option::Some(None), [None].first(), () == None);
}
```

```text
Mina None
4 None
None None true
```

Accessing `absent.name` directly is an error. Use `absent?.name` for a
nullable result, `absent!.name` to leave the function on absence, or an
`is not None` guard to narrow an immutable binding.

## Rules

- `None` and `()` denote the same singleton. `NoneType`, `None` and `()`
  in type position all denote its type. A procedure returns this value.
  `None.is_none()` is `true` and `None.is_some()` is `false`. These tests
  inspect presence. Both `Some(0)` and `Some(false)` are present.
  The prelude spellings `Some` and `None` have full paths
  `std::core::Some` and `std::core::None` in expressions and patterns.
  On an unannotated parameter or a raw `PyObject` the two prelude
  predicates test Python identity with `None`. Skip attribute lookup,
  equality and truth conversion. Keep methods on declared Python classes.
- `T?` abbreviates `T | None`. `Option<T>` is an alias for that same type.
  The suffix binds to the preceding type atom. Parenthesize a function
  type before making the function itself optional. Repeated options
  collapse, including after type parameter substitution.
- An ordinary payload enters the union through the usual widening rules.
  `Some(value)` and `Option::Some(value)` explicitly request a nullable
  value. `Option::None` also remains available. `Some(None)` is `None`.
  A `Some(x)` pattern matches a present payload, a `None` pattern matches
  absence. The qualified forms have the same behavior. Preserve the
  meaning of unrelated user variants.
- A safe access `value?.field` or `value?.method(args)` evaluates the
  receiver once. On absence it yields `None` and skips the access and
  arguments. Otherwise it uses ordinary member lookup. The result is
  nullable. The operation never returns from the enclosing function.
- A lookup in a dictionary of nullable values can return `None` for both
  an absent key and a stored `None`. Use membership to distinguish them.
  A provided lookup default applies only when the key is absent.
- Python callers and callees see the payload or Python `None`. Use the
  existing union representation internally where a target needs a tag.
  No extra option tag is observable. `Result<T, E>` remains a separate enum.

## Alternatives and costs

A separate tagged `Option` preserves the difference between a missing
value and a present singleton. We chose one spelling and one meaning for
absence. Use a record or a tagged enum when a program needs more states.

## Compatibility

This supersedes the distinct unit and optional values in RFCs 0004 and
0009. Printed values, coverage and type identity change. Migrate postfix
propagation from `x?` to `x!`, including before a dot.

## Verification

Check equal types after alias expansion, nested lookup, Python round trips,
safe access with observable arguments, pattern coverage and propagation.
Exercise CPython, Wasm and native execution.

## Decision and evidence

The language discussion chose a single absence value and retained
constructor and pattern shorthand for existing Goo programs.

The [checker](../src/check/nullable.rs) preserves the tags of present
members and passes layout information to erased functions when needed.
[Portable examples](../tests/conformance/outcomes.rs) exercise safe
navigation, the singleton, generic closures and typed patterns.
[Dictionary lookups](../tests/conformance/dictionary_lookups.rs) cover
membership and defaults. [Python clients](../tests/cli/python_unions.rs)
check reference identity and absence in both host implementations.
