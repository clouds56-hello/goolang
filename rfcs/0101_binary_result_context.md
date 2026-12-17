# RFC 0101 · Byte-array context for binary transformations

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Byte literals](0014_contextual_byte_literals.md), [Text methods](0021_text_methods.md), [Union context](0028_union_context.md), [Uniform calls](0083_uniform_calls.md), [Binary operators](0094_binary_operators.md), [Appending to literals](0096_append_context.md), [Joining iterables](0100_iterable_join.md)

## Problem

The declaration `let mut label: bytearray = b"goo";` selects an editable buffer. Adding `.upper()` to the right side requires a redundant conversion even though uppercasing a byte array returns another byte array. The same problem occurs when splitting a literal into editable fields or taking a slice.

## Guide

```rust
fn main() {
  let mut label: bytearray = b"  goo  ".strip().upper();
  let before = label.memoryview();
  label[0] = ord(b"Z");
  println(before.decode(), label.decode());

  let words: [bytearray] = split(b"left/right", b"/");
  let mut side = words[1];
  side[0] = ord(b"R");
  println(words[1].decode(), side.decode());

  let mut key: bytearray = b"id=42".partition(b"=").0;
  let value: bytearray = b"id=42".split(b"=")[1];
  key[0] = ord(b"I");
  println(key.decode(), value.decode());

  let tag: (bytearray, bytearray, bytearray) = b"id=42".partition(b"=");
  let digits: bytearray = b"[42]"[1..3];
  assert(tag.2 == digits);
  println(tag.0.decode(), digits.decode());
}
```

```text
GOO ZOO
right Right
Id 42
id 42
```

The type of `label` lets `b"  goo  "` start as a byte array. The view still reads the earlier spelling. The element type of `words` makes the receiver of `split` a byte array. The three field types of `tag` agree on the same input type.

A stored value keeps its type. After `let raw = b"goo";`, `let tag: bytearray = raw.upper();` is an error. To edit a copy, write `let mut tag = bytearray(raw).upper();`.

## Rules

- Use the expected type of the whole expression. For a binary operation that preserves the receiver's kind, pass a `bytearray` hint to a byte-literal receiver when the result requires an array. Keep the default `bytes` when no result type is known. A `mut` binding alone does not change the type.
- For `upper`, `lower`, `capitalize`, `title`, `swapcase`, `replace`, `removeprefix`, `removesuffix`, `strip`, `lstrip`, `rstrip`, `ljust`, `rjust`, `center`, `zfill`, `expandtabs`, `translate` and `join`, match `bytearray`. For `split`, `rsplit` and `splitlines`, match `[bytearray]`. For `partition` and `rpartition`, match `(bytearray, bytearray, bytearray)`. Keep the same type for all fields of one result.
- A direct index on a built-in split or a numeric field on a built-in partition can provide the same context for the selected result. For example, the type of `key` can select three array fields because all three have the same kind. Keep the existing rules for stored collections, method calls and other user-defined functions.
- For a slice that returns `bytearray`, pass the context to the source. Preserve the existing context for slices of lists and traversals. A slice of a view remains a view.
- In a union result, require the matching array result and the absence of the corresponding `bytes` result. For example, `[bytearray] | None` can select an array for `split`. With `[bytes] | [bytearray]` the default remains `[bytes]`. A mixture such as `(bytearray, bytes, bytes)` gives no context.
- Apply these rules only to the selected built-in operation. Keep receiver methods, lexical functions and callable fields ahead of the prelude. Both `upper(value)` and `value.upper()` follow the same rules. Keep other arguments, slice bounds, search results, text, views, stored buffers and overload selection independent. Explicit conversions keep their specified type.
- Carry the hint through nested transformations and existing result positions, including branches, return values, typed arguments and list elements. Evaluate the source and each supplied argument once in source order. Keep the resource checks and GC snapshots of an explicitly typed byte-array receiver.

## Alternatives and costs

Using `bytearray(raw)` is useful for an existing value. For a fresh literal the conversion repeats a type already present in the declaration. Allowing every `bytes` value to become an array implicitly would make a later annotation change the meaning of calls on stored data. Restricting the rule to result shapes that identify a receiver keeps the input predictable and avoids changes to overload ranking.

## Compatibility

Existing unannotated literals, conversions, declarations, host layouts and functions retain their meaning. The rule accepts additional calls that previously required an array constructor. It adds no runtime operation.

## Verification

Compile the guide and the rejected stored-value case. Compare the two call forms with an explicit constructor across all four binary formats, including case conversions, slices, nested chains, branch results, output unions, list and tuple results. Check local callbacks, explicit imports, sibling declarations, methods, evaluation order, empty inputs, invalid types, snapshots and resource limits. Verify Wasm and CPython host values across collection.

## Open questions

Should this extend to other projections, such as fields with different types or values returned by a generic container? That would involve more than the receiver type of one built-in operation.

## Decision and evidence

Proposed after comparing typed literals and explicit constructors over 24 operations. Direct `join` already takes its separator type from context. The remaining 23 operations reject the corresponding annotated literal.

Review added direct projections. An expected `Option<bytearray>` can give an element type to `split().first()`. Reading the first field with `split()[0]` should also work with an expected `bytearray`. The rule is limited to the two built-in result shapes.

Implemented the rule with the [existing type preview](../src/check/related.rs). Reading only a block's last expression could pick an outer function when a local callback had the same name. The preview now sees the entire receiver, including the bindings leading to that call. A projected type reaches only the [selected built-in](../src/check/calls/uniform.rs).

The [conformance cases](../tests/conformance/binary_context.rs) exercise the guide, shadowing, union choices, evaluation order, exits and size checks. The [checker tests](../tests/check.rs) keep stored values and other signatures independent. The [module tests](../tests/cli/modules.rs) cover explicit imports and receiver precedence. The [order tests](../tests/order.rs) compare both call forms and explicit array construction across all four binary formats. A [shared fixture](../tests/fixtures/binary_context.goo) verifies native results and snapshots in [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs). Try [the kiosk](../examples/kiosk.goo) for a complete program.
