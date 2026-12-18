# RFC 0120 · Repeating a tuple

**Status** Proposed
**Opened** 2026-12-18
**Related work** [Constants](0006-public-constants.md), [List operators](0048-list-operators.md), [Selecting from literals](0106-literal-selection.md), [Tuples as sequences](0114-tuple-sequences.md), [Concatenating tuples](0117-tuple-concatenation.md)

## Problem

A light alternates between two states. A controller expects two cycles, each made up of a state, a duration, another state and another duration. A caller can write `pulse + pulse` for two cycles, but spelling out a longer pattern is tedious. Writing `read_pulse() + read_pulse()` would read the device twice. Each position needs to keep its own static type.

## Guide

```rust
fn main() {
  let pulse = ("on", 2, "off", 1);
  let pattern = pulse * 2;
  println(pattern, pattern.5);

  let steps = 3 * (1, 2) + (4,);
  println(steps, steps.sum());
}
```

```text
("on", 2, "off", 1, "on", 2, "off", 1) 2
(1, 2, 1, 2, 1, 2, 4) 13
```

The repeat count determines how many fields the result has. A named constant works in either position. For example, define `const CYCLES: int = 1n + 2;` and write `CYCLES * pulse`. A local `let cycles = 3;` cannot supply this information. For a runtime count or a possibly empty result, use a list. Write `list((1, 2)) * cycles` for a flat list of numbers or `[pulse] * cycles` for a list of complete cycles.

## Rules

- Keep the existing precedence and associativity of `*`. A nonempty tuple of width `w` multiplied by a positive count `n` in either order yields a tuple of width `w * n`. Copy the fields in order, preserving each type, including nested tuples, functions, unions and generic parameters. `(pair,) * 2` holds two pairs. `pair * 2` repeats the fields of the pair.
- Accept an integer literal or a visible `i32` or `int` constant, including a qualified name or an imported alias. Resolve declarations across the package using ordinary lexical scope. A local or parameter can shadow an unqualified constant. Put computations in the constant declaration. Reject a count supplied by a variable, call or inline calculation, even if an optimizer could fold it.
- Reject zero and negative counts. Empty parentheses `()` denote unit. A one-field tuple containing unit, `((),)`, is a valid source. A count of one keeps the original value. An assignment such as `pair *= 2` would change the type of the binding and is rejected. Bind the result to a new name.
- Evaluate the tuple expression once, including each written field in source order. Copy field values without reevaluating expressions or recursively cloning objects. Keep the usual rules for exits, mutable bindings, snapshots, captured values and traced references. The count needs no runtime computation.
- An expected tuple can supply the source type if the width is known and every copy expects the same sequence of field types. In a union use only a unique matching shape. For example, `let rows: ([int], [int]) = ([],) * 2;` gives the empty list its type. A stored tuple keeps its existing types. A result of type `(int, i32)` cannot come from `(1,) * 2`.
- A direct selection from fresh tuple literals joined by `+` or repeated with `*` can supply a type to the selected source field. For example, `let ids: [int] = ((1,) + ([],) * 2).2;` checks the list once. An immediate sequence consumer can use an element type or agreeing neighboring fields, as in `list(([],) * 2 + ([3],))`. The usual common element type requirement applies to iteration and dynamic indexing.
- Check the result against the expanded type limits before copying fields. The root uses one node. Each copy costs the sum of its field subtrees. A single scalar can repeat 16,383 times. A singleton containing a list of scalars can repeat 8,191 times. The nesting limit stays at 128 levels. Counts larger than the machine integer range must fail without wrapping.
- Use native tuple multiplication on CPython. On Wasm allocate one traced block for a product with more than one copy. Copy the source words once and grow the initialized prefix by doubling it, taking only the needed words on the final step. The public representation of a tuple stays the same.

## Alternatives and costs

A variable count could produce a list of the repeated fields when they all have one type. That would make the result kind depend on how the count was written. An empty tuple result for zero copies would also need its own type or special handling of unit. The existing list operators already cover both cases. A fixed product costs one reference or word per result field, even when many fields hold the same object. The checker also stores each field type.

## Compatibility

Keep numeric, text, binary and list multiplication unchanged. Some previously rejected programs now compile. No new syntax, imports or host helpers are required. Rust consumers that match the public IR exhaustively need to handle `Op::TupleRepeat { source, width, count }`. The width counts fields in the source.

## Verification

Run the guide and an eight-step rhythm. Check both orders, constants, aliases, shadowing, generics, overloaded calls, captures, effects, mixed sums and products, contextual literals and nested values. Reject dynamic counts, invalid widths, incompatible contexts and oversized types. Compare values with explicit repetitions. Check native object identity, Wasm collection, generated code size, prior operators, declaration order and reproducible artifacts on all five hosts.

## Open questions

A later proposal could consider a general syntax for constant expressions in type-dependent positions. This design follows the literal and named constant rule used for checked format specifications.

## Decision and evidence

The prototype preserved previously valid operator programs in two comparison suites. A first attempt passed context only from a complete tuple annotation. Selecting a field or converting a repeated literal into a list then lost useful information. Routing the hint to the written source field covers those cases while preserving a single evaluation. Further checks cover diagnostics, limits and the cost of very wide products.
