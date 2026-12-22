# RFC 0300 · Transparent enums

**Status** Accepted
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
- A matching payload can enter the enum in an expected type context.
  Matching and explicit construction follow ordinary enum syntax. The
  representation reuses union discrimination. A backend may need a tag
  to distinguish types which share a machine representation.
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

The language discussion favored nominal names with transparent
construction for disjoint variants.
