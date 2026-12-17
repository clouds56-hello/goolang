# RFC 0090 · A dictionary from keys and a shared value

**Status** Implemented, callbacks extended by [0112](0112-qualified-callbacks.md)
**Opened** 2026-12-17
**Related work** [Managed values](0008-managed-values.md), [Keyed collections](0010-keyed-collections.md), [Explicit arguments](0019-explicit-type-arguments.md), [Comprehensions](0023-comprehensions.md), [Uniform calls](0083-uniform-calls.md), [Lookup defaults](0088-get-default.md)

## Problem

A trip visits some towns more than once. To count visits in itinerary order, create one entry for each distinct town and start every count at zero. A dictionary comprehension works for a literal zero, but `{town: initial() for town in towns}` calls `initial` for every occurrence. A program that needs one shared result must evaluate it separately. The difference matters for callbacks, snapshots and effects.

## Guide

```rust
fn main() {
  let towns = ["Halifax", "Lima", "Halifax", "Bergen"];
  let mut visits = dict::fromkeys(towns, 0);
  for town in towns {
    visits[town] += 1;
  }
  println(visits);
  println(dict::fromkeys("aba"));
}
```

```text
{"Halifax": 2, "Lima": 1, "Bergen": 1}
{"a": None, "b": None}
```

Each town keeps the position of its first visit. The default value is `None` when omitted. The entry exists even when its value is `None`, so `"a" in dict::fromkeys("aba")` is true.

For an empty list of keys, `dict::fromkeys([], 0)` cannot infer a key type. Supply context with `let counts: dict<str, i32> = dict::fromkeys([], 0);` or use `dict::<str, i32>::fromkeys([], 0)`. Use a comprehension if each key needs its own calculation.

## Rules

- `dict::fromkeys(keys)` and `dict::fromkeys(keys, value)` are direct calls to a built-in associated function. Type arguments go on the owner. An alias of a dictionary type, including a generic or imported alias, can name the owner. Apply ordinary argument counts and types to the alias before expanding it. Calls take positional arguments. [RFC 0112](0112-qualified-callbacks.md) extends this interface to typed function values.
- The association adds no free function to lexical scope. A user declaration called `fromkeys` continues to control a bare or dot call, and a receiver method keeps priority. `dict::fromkeys` always requests the dictionary operation.
- Evaluate the key source once and then evaluate the supplied value once, including for empty input. Run both before inserting entries. Early exits and failures in either expression keep their ordinary order. Reuse the resulting value for each distinct key. An update of one binding keeps all earlier values and captures alive under the existing GC rules.
- Traverse the keys in ordinary iteration order. A dictionary supplies keys, a set supplies sorted members, text supplies single-scalar strings, and binary data supplies `i32` elements. Accept composed iterables with scalar elements. Preserve first position and use the ordinary equality, orderability and NaN checks for dictionary keys.
- Return `dict<K, V>`. Infer `K` from the element type and `V` from the supplied value or `None`. A concrete owner or one matching expected result can give context to literals, empty inputs and callbacks. The same value type must work for every entry. For example, `dict::<str, i32>::fromkeys(["x"])` fails because `None` cannot initialize an `i32`. A value type that includes `None` accepts the omitted value.
- Retain the existing dictionary representation on Wasm and CPython. The result is an ordinary dictionary and has the same lookup and indexed update behavior as a literal.

## Alternatives and costs

A comprehension with a local initializer can reproduce the operation today. The associated function states the shared-value rule explicitly and handles the common `None` case with one argument. A free function would introduce a new prelude name visible in dot calls as well. Reusing the existing dictionary builder may create temporary pairs for repeated keys. No extra host interface is needed.

## Compatibility

This enables a previously rejected associated call on dictionary types. Existing `dict(pairs)` construction, custom functions and methods, import scoping and host representations keep their meaning.

## Verification

Run the guide, ordinary and type-qualified calls, imported aliases, early exits, repeated keys, typed empty inputs and failures. Compare projected and saved keys with direct iteration. Hold shared callbacks and byte arrays through collection and indexed updates. Verify execution on every host, native dictionary types, checked diagnostics and binary identity under source permutations.

## Open questions

Constructing a fresh value by calling a function per distinct key could be a separate operation. Comprehensions already cover one call per input position.

## Decision and evidence

Choose a direct associated function with one shared initializer and ordinary dictionary storage. The [constructor](../src/check/collections/from_keys.rs) uses the same type arguments and result context as other data constructors. The [mailroom](../examples/mailroom.goo) starts every tray with the same empty list and then updates one entry at a time.

The [execution tests](../tests/conformance/from_keys.rs) cover the guide, typed empty inputs, repeated keys, early exits and receiver priority after selecting an overloaded value. The [host fixture](../tests/fixtures/from_keys.goo) exercises dictionary order, sparse ranges and callbacks across collection in [Wasm](../tests/wasm.rs) and [Python](../tests/python.rs). The [order tests](../tests/order.rs) compare inferred, explicit and aliased owners across source permutations.

A prototype treated an unresolved overload as an empty value during receiver lookup. An indexed call could select a free function when the stored value had a method. The [preview](../src/check/related.rs) now preserves uncertainty through constructors and projections. All 8,064 generated method calls matched their type-qualified counterparts byte for byte in each format. On each of five hosts a separate model checked 108,000 dictionaries built from 1,296,797 input keys and 747,115 distinct entries.
