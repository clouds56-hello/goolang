# RFC 0300 · Transparent enums

**Status** Implemented
**Opened** 2026-12-22
**Related work** [Union types](0007-union-dispatch.md), [Nullable values](0298-nullable-values.md)

## Problem

An API should be able to name the alternatives of a union without
requiring callers to wrap every input or store a second discriminant.

## Guide

```rust
#[transparent]
enum Input {
  Text(str),
  Binary(bytes),
}

fn read(input: Input) -> str {
  match input {
    Input::Text(text) => text,
    Input::Binary(data) => data.decode(),
  }
}

fn main() {
  println(read("hello"), read(b"world"));
}
```

```text
hello world
```

An enum containing both `Name(str)` and `Title(str)` needs an explicit
tag. Remove `#[transparent]` to retain both variants.

## Rules

- `#[transparent]` applies to an enum. Keep its nominal identity,
  methods and qualified constructors. Ordinary enums remain tagged.
- Each payload determines one variant. Reject overlapping alternatives.
  An empty alternative denotes the singleton `None`. A variant may have
  at most one field. Use a tuple for several values.
- Expand aliases and union fields before checking for duplicate members.
  Generic alternatives need a stable, disjoint outer shape. For example,
  `Many([T])` and `End` are valid. `Value(T)` and `End` would overlap for
  `T = None`. Use `T?` for a nullable generic.
- A matching payload can enter the enum in an expected type context.
  Matching and explicit construction follow ordinary enum syntax. The
  representation reuses union discrimination. A backend may need a tag
  to distinguish types which share a machine representation.
- Prefer an exact payload overload. Two unrelated transparent enums
  accepting the same argument need an explicit choice at that call.
  Retain qualified variant names in Goo display and use ordinary
  exhaustive matching. A single variant stores its payload directly.
- Checked Python interfaces exchange the underlying objects. Require
  distinct Python alternatives as in [RFC 0263](0263-python-union-types.md).
  For example, `i32` and `int` can be distinct within Goo but share a
  Python class. A checked Python interface must choose one of them.
  Recursive payloads work in Goo. A checked Python conversion requires
  a finite expansion. Nested applications such as `Id<Id<int>>` qualify.
- `Result<T, E>` remains tagged even when the two payloads are equal.
  `Option<T>` is a nullable alias with its own flattening rule.

## Alternatives and costs

A type alias gives up nominal identity. A guaranteed tag-free layout
would disallow useful combinations on targets where values share a
representation. The requirement here is a single discriminant at most.

## Compatibility

The attribute is opt-in. Selecting it changes construction rules and may
change the storage layout.

## Verification

Exercise qualified constructors, implicit inputs and matching on all
targets. Reject ambiguous, malformed and overlapping alternatives.
Compare the representation with the corresponding union.

## Decision and evidence

The [cross-target examples](../tests/conformance/transparent.rs) cover
methods, generic fields, alias patterns and union subsets. [IR checks](../tests/check.rs)
compare construction against the same plain union and verify that a
single-variant wrapper needs no packing. [Python tests](../tests/cli/python_unions.rs)
exercise direct bindings, nullable values, callbacks and class identity
through bytecode and native modules.
