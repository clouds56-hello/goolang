# RFC 0117 · Concatenating tuples

**Status** Implemented
**Opened** 2026-12-18
**Related work** [List operators](0048-list-operators.md), [Uniform calls](0083-uniform-calls.md), [Selecting from literals](0106-literal-selection.md), [Tuples as sequences](0114-tuple-sequences.md)

## Problem

A sensor has a location and an identifier. Each reading supplies a number and a unit. To combine the two pairs into a record, a caller currently needs to spell out every field, for example `(location.0, location.1, sample.0, sample.1)`. Changing either pair means updating every such expression. A list would need a single element type and would lose the field positions in the type.

## Guide

```rust
fn main() {
  let location = ("Pier", 12);
  let reading = location + (18.5, "°C");
  let (name, sensor, value, unit) = reading;
  println(name, sensor, value, unit);

  let scores = (8, 9) + (10,);
  println(scores, scores.sum(), location);
}
```

```text
Pier 12 18.5 °C
(8, 9, 10) 27 ("Pier", 12)
```

Both operands keep their original values. The third field of `reading` has type `float` and the fourth has type `str`. Use `reading.2` or unpack it. Every field of `scores` has type `i32`, so you can also loop over it, add up its values or index it with an expression.

Writing `location + 18.5` is an error. To add a single field, include the comma in `location + (18.5,)`. To keep a whole pair in one field, use `location + (sample,)`. Empty parentheses `()` mean unit. A one-field tuple containing unit is `((),)`.

## Rules

- Keep the precedence and left associativity of `+`. Two nonempty tuples of widths `m` and `n` produce a new tuple of width `m + n`. Preserve the order and static type of each field, including nested tuples, generic parameters, callbacks and unions. Tuple addition requires no common element type.
- Evaluate the left operand once, then the right once. An early exit keeps its normal control flow. Copy the field values into the result. Lists, buffers, views and captured values follow their existing snapshot and garbage collection rules. A later update through a mutable binding leaves the old tuple intact.
- An expected tuple can supply types to the two operands when their widths identify the split. For a union use only a unique compatible tuple shape. A direct overloaded call chooses its target from the arguments. If the other width is fixed, the chosen result must fit the remaining positions. Check ordinary defaults when the boundary is unknown. A caller can give an intermediate value its own type, for example `let names: ([str],) = ([],);`.
- A sum composed entirely of nonempty tuple literals gets the same context as the combined literal. For example, `let ids: [int] = list((1,) + (2,));` checks both fields as `int`. A positional selection can supply a type to just its field. An immediate sequence consumer can use compatible neighboring fields to complete an empty list. Ordinary tuple fields are independent, so `let row = ([],) + ([1],);` still needs a type. Stored values retain their own types.
- Apply the expanded type limits of 16,384 nodes and 128 levels to the result. A tuple with 16,383 scalar fields fits. A nested field uses more than one node. A new binding can hold a wider tuple. A tuple variable cannot grow by `+=` because the result would have a different type.
- Reject mixing tuples with individual items, lists or unit. Keep the existing addition rules for numbers, text, binary values and lists. The ordinary tuple rules for indexing, matching, unpacking and iteration apply to the result. Overload visibility and method priority are unchanged.
- Wasm allocates one traced result for two saved operands, copying first the left words and then the right words. CPython uses native tuple addition. An all-literal expression may construct the combined tuple directly, in field order.

## Alternatives and costs

Writing out every projection works for a small pair. It repeats the field numbers, can evaluate an expression more than once and makes the emitted code grow with the number of fields. A dedicated method would give a second spelling for a familiar sequence operation and introduce a new name into method lookup. A linked representation would make field selection and native calls more expensive. Keeping a flat result costs one word per field on Wasm and one reference per field on CPython. Repeated joins of saved tuples copy intermediate results. Use a list when the number of items changes at runtime.

## Compatibility

Existing valid programs keep their operator meanings and public tuple layouts. Some previously rejected expressions now type check, and errors involving a tuple and a different kind of value can suggest a fix. No new Wasm imports or Python helpers are required. Rust consumers matching the public IR exhaustively need an arm for `Op::TupleConcat { left, right, left_width, right_width }`. The widths count fields.

## Verification

Run the guide and a color swatch example. Check singletons, mixed fields, aliases, nested values, generic and overloaded calls, positional and dynamic selection, union contexts, captures, effects and early exits. Compare literal joins with direct literals. Reject invalid operands, ambiguous empty lists, incompatible stored values, changing assignment widths and oversized results. Check package permutations, native tuples, Wasm retention after collection, prior operators and reproducible builds.

## Open questions

Repetition needs a separate decision about the count, zero results and the static result type. This proposal covers concatenation only.

## Decision and evidence

The local prototype compared direct projection of each field with a single operation on two tuples. The latter keeps the generated function short even at the type limit. Deriving a split from just one known width changed the meaning of some programs whose other operand returned early. The revised rule requires evidence for both sides, allowing a direct overload to choose independently. The [checker tests](../tests/check.rs) cover both early exits, the type limit, field diagnostics and the emitted operations.

The [swatch example](../examples/swatches.goo) retains three color components and adds an alpha channel. The [execution tests](../tests/conformance/tuple_add.rs) check callbacks, snapshots and literal contexts. The [package tests](../tests/cli/modules.rs) verify method priority and block imports. The [order tests](../tests/order.rs) compare all four application and test formats. Both [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) use the [same exported joins](../tests/fixtures/tuple_add.goo) after releasing the two inputs.
