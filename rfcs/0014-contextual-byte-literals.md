# RFC 0014 · Contextual byte literals

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Primitive values](0009-python-primitives.md), [buffers and views](0011-ranges-and-buffers.md), [dispatch](0007-union-dispatch.md)

## Problem

An editable literal currently requires `bytearray(b"goo")` even where a declaration or parameter specifies `bytearray`. The extra constructor makes the distinction between the literal and the variable hard to see. The checker also evaluates receivers before it knows whether a single signature supplies an expected type.

## Guide

```rust
fn main() {
  let mut data: bytearray = b"goo";
  let old = memoryview(data);
  data[0] = 71;
  println(old.decode(), data.decode());
  let apply = edit;
  println(edit(b"goo"), b"goo".edit(), b"goo".apply());
}

fn edit(input: bytearray) -> str {
  input.with_byte(0, 71).decode()
}
```

All three calls receive a fresh byte array. This prints

```text
goo Goo
Goo Goo Goo
```

`let mut data = b"goo"; data[0] = 71;` still fails. The variable has type `bytes`. Add the `bytearray` annotation for indexed updates. To convert an existing byte string `raw`, write `bytearray(raw)`.

## Rules

- A byte literal defaults to `bytes`. Where the expected type is `bytearray`, create a fresh byte array. Where a union accepts both types, prefer `bytes`. A union that accepts `bytearray` and excludes `bytes` gives the literal the `bytearray` context.
- Apply the rule to ordinary contextual positions, including initializers, reassignments, returns, arguments, branches, tuple and list elements, record fields and enum payloads. A named `bytes` value retains its own type. Public constants remain scalar values.
- A unique signature of the requested arity provides context for its first argument in direct and dot calls. Apply the same rule to calls through function values. This also gives integer literals, lambda parameters and empty lists the same context in each form. Multiple candidate signatures supply no hints. Use the default literal type for overload resolution.
- Evaluate each receiver exactly once and before reading a local callable and remaining arguments. Type checking may inspect a callee first. Keep the order of effects intact on both targets.
- Indexed updates still require a mutable local and preserve snapshots. Use existing byte-array construction on both targets. A typed literal can cross a CPython host interface as a native `bytearray`. A Wasm result uses a fresh managed allocation.

## Alternatives and costs

Inferring `bytearray` solely from `mut` would silently change existing programs that reassign byte strings, dispatch to a `bytes` overload or use bytes as dictionary keys. A second literal prefix would duplicate the role of type annotations. Contextual typing requires knowing the signature before lowering arguments, which the compiler already does for ordinary calls.

## Compatibility

[RFC 0102](0102-shared-parameter-types.md) also lets several overloads supply `bytearray` when they agree on the type of the written argument. Disagreement between `bytes` and `bytearray` keeps the default.

[RFC 0100](0100-iterable-join.md) applies array context to a literal separator. [RFC 0101](0101-binary-result-context.md) extends the rule to binary transformations, splits, partitions and slices.

[RFC 0096](0096-append-context.md) lets the prelude operations `append` and `with_byte` supply array context to a byte literal.

[RFC 0094](0094-binary-operators.md) extends byte-array literal context through concatenation and repetition and permits a byte view on the right of `+` and `+=`.

Unannotated literals keep their type. Direct calls remain unchanged except where the new rule accepts a previously rejected literal. A unique receiver parameter can now supply the same literal context as a direct call. Use an explicit annotation when an overload needs the array type.

## Verification

Run the guide on each target. Test named inputs, ambiguous and unique contexts, receiver forms, side effects, aggregate fields, unions, aliases, forward declarations, overloads and the two native host interfaces.

## Decision and evidence

Use the declared type to select editable literals. Keep existing variables and overload resolution predictable. [Sequence tests](../tests/conformance/sequences.rs) exercise the guide, aggregates, effect order and function values. The [Wasm](../tests/wasm.rs) and [Python](../tests/python.rs) suites check fresh allocation per call. The [packet example](../examples/sequences.goo) uses an annotated literal.
