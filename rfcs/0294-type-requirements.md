# RFC 0294 · Inferred type requirements

**Status** Implemented
**Opened** 2026-12-22
**Related work** [Keyed collections](0010-keyed-collections.md), [generic aliases](0018-generic-aliases.md), [type arguments](0137-type-argument-placeholders.md), [interface bounds](0292-interface-bounds.md)

## Problem

A dictionary reader can work with any valid key. A function that
removes duplicates can use the same dictionary entirely inside its
body. Both depend on the key rule, and so do their callers. Repeating
a list of constraints on every helper obscures that dependency and
makes it easy for the list to drift when an implementation changes.

## Guide

```rust
pub fn unique<K>(xs: [K]) -> [K] {
  let mut seen: dict<K, bool> = {};
  for x in xs { seen[x] = true; }
  seen.keys()
}

fn read<K, V>(items: dict<K, V>, key: K) -> V {
  items[key]
}

fn main() {
  let names = unique(["lime", "pear", "lime"]);
  println(names[0], names[1], read({3: "fig"}, 3));
}
```

```text
lime pear fig
```

In `read` the parameter already says
that `dict<K, V>` must be a valid type. In `unique` the local variable
implies `where dict<K, bool>`. You may also write the requirement.

```rust
fn distinct_count<T>(xs: [T]) -> i32 where dict<T, bool> {
  unique(xs).len()
}
```

Removing the clause leaves this function's contract unchanged.
Replacing the call with a different algorithm can change an inferred
contract. Keep a written requirement when the restriction is intentional
even if a future body stops using the dictionary.

`unique([[1], [2]])` fails at the call. A list cannot be a Goo
dictionary key. Pass scalar identifiers or use an algorithm that
doesn't require a dictionary. `read({"a": [1]}, "a")` is fine.
The list is a value.

## Rules

- A type requirement says the named type must be valid after
  substitution. It grants no new operations on the type parameters.
  `where dict<K, bool>` does not grant `<` on `K`. An interface
  bound still declares the methods a generic body may call.
- A function or method may write `where` after its result type or
  after `)` when the result is omitted. Follow it with one or more
  comma-separated types in the declaration's ordinary type scope.
  Check written requirements even if the body never uses them.
- Infer requirements from input and result types, bounds, defaults,
  body annotations, inferred collection types and selected calls or
  references. This includes public declarations. A discarded overload
  candidate contributes nothing. A function value satisfies the
  requirements when it is formed.
- Expand aliases and substitute the arguments of generic data types
  into the requirements of their fields, variant payloads and interface
  signatures. A use of `Index<K, V>` with an `entries: dict<K, V>`
  field constrains `K` even when no field is read.
- A dictionary key or set member may be a parameter or one of the
  [existing scalar keys](0010-keyed-collections.md). Reject a known
  invalid type at its use, including inside an unused declaration.
  `dict<[K], bool>` is always invalid. A bare parameter carries the
  requirement back to its caller. No new scalar operations or Python
  container conversions are implied.
- Solve dependencies across the package, including mutually recursive
  definitions. Substitute by parameter position. The current key rule
  needs one fact per constrained parameter, independent of the value
  type of a dictionary. Repeated paths and recursive calls must terminate
  without expanding an unbounded chain of types. If the value type
  grows beyond the type expansion limit or is unavailable in a caller,
  show the equivalent key requirement `dict<K, ()>`. The actual values
  and their types are unchanged.
- Report effective requirements in `goo ir`, including requirements on
  public functions that are only callable from Goo. As with interface
  bounds, use a concrete wrapper for a host entry point.
- CPython, Wasm and native code preserve the concrete collection's
  ordering, equality, NaN checks and evaluation order. Forward the
  selected key kind through generic calls and captured functions.

## Alternatives and costs

Requiring `K: DictKey` in each signature stabilizes the written API,
but callers must repeat an implementation detail through long chains.
Inferring only from signatures leaves `unique` with the same problem.
Inferring from bodies makes implementation changes observable to
callers. Showing the effective contract helps reviewers spot the change.

An empty dictionary can leave its key open with
`let mut seen: dict<_, bool> = {};`. The
[placeholder rules](0137-type-argument-placeholders.md) use the
operand `x` of `seen[x] = true` to infer `K` in the example.
The requirement follows from that inferred type. Knowing that a
type is a valid key alone cannot choose among several parameters.

## Compatibility

This extends the concrete-key rules in RFCs 0010 and 0018. Existing
concrete dictionaries and sets keep their behavior. A public helper
that acquires a new inferred requirement can reject existing callers.

## Verification

Check forward and recursive dependencies, multiple parameters,
aliases, data declarations, defaults, references, interface bounds
and the effective contract. Reject invalid concrete keys at the
source application. Exercise construction, reads, updates, iteration,
removal and floating-point keys across targets. Compare reordered
packages and ensure inference follows only the chosen overload.

## Decision and evidence

The design discussion favored treating the use of a type as part of
the contract. An internal dictionary can restrict callers just as
much as a dictionary parameter. Allow an optional written clause to
document or retain that restriction.

The [checker tests](../tests/type_requirements.rs) cover public
contracts, rejected applications and long dependencies. The
[execution tests](../tests/conformance/type_requirements.rs) exercise
all key types on Wasm, CPython and native code. The
[package tests](../tests/order.rs) compare artifacts after moving
declarations. The [tally example](../examples/collections.goo) uses
the same implementation for text and numeric keys.
