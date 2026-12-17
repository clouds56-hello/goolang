# RFC 0096 · Context for append and with_byte

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Buffers and views](0011-ranges-and-buffers.md), [Contextual byte literals](0014-contextual-byte-literals.md), [List operators](0048-list-operators.md), [Uniform calls](0083-uniform-calls.md), [Binary operands](0094-binary-operators.md)

## Problem

Both `append([], 1)` and `[].append(1)` fail before the compiler considers the new element. A result annotation such as `let counts: [int] = [1].append(2);` arrives too late to influence either literal. The checker also rejects `b"goo".append(100)` and suggests a list, even though the byte-array operation determines which buffer type the literal needs.

## Guide

```rust
fn main() {
  let sizes = [].append(2).append(3);
  let totals: [int] = append([1], 2);
  let rows = [[]].append([3, 4]);
  println(sizes.sum(), totals, rows);

  let word = b"goo".append(100);
  let old = word.memoryview();
  let title = with_byte(word, 0, 71);
  println(old.decode(), title.decode(), b"tea".with_byte(0, 112).decode());
}
```

```text
5 [1, 2] [[], [3, 4]]
good Good pea
```

The element `2` gives the first list its type. The result annotation chooses the arbitrary precision integer type for both elements of `totals`. The last row gives the empty row its element type. The byte literals become byte arrays where the operation needs an array. Each update returns a new value. Earlier bindings and views retain their contents.

A stored byte string keeps its type. For `let raw = b"goo";`, writing `raw.append(100)` is an error. Use `raw + b"d"` for a byte string or `bytearray(raw).append(100)` for an editable result. Give two empty inputs a type, as in `let rows: [[str]] = [].append([]);`.

## Rules

- Apply the rules to the prelude operations after ordinary uniform call lookup. A receiver method, lexical callback or visible declaration uses its own signature. A callable field can take precedence in the dot form. Preserve the winning declaration's arity and visibility checks.
- `append` takes a list and one element, or a byte array and one `i32` byte. `with_byte` takes a byte array, an `i32` index and one `i32` byte. The result has the receiver’s type. Evaluate the receiver first, then the other arguments once, in source order. Keep existing bounds and byte checks. If the appended item always exits, skip the update and retain the known receiver type when inferring other branches.
- When the receiver is a list expression, pass a unique expected list type to that expression. A union can supply one applicable list type. With multiple list types, follow the usual literal defaults. Infer an incomplete list from the appended element where possible. Use evidence from the receiver for the argument, including nested positions. Never convert an existing list or its elements to a different type.
- When the receiver can be a byte literal, give it `bytearray` context. This includes literals reached through a block, a generic identity call or a binary expression. A stored `bytes` or `memoryview` still requires a conversion. A standalone byte literal still defaults to `bytes`.
- Further calls can use the type of the result. For example, `[].append(1).sum()` returns `1`, and `let data: [bytearray] = [].append(b"x");` constructs a list containing one byte array.

## Alternatives and costs

Requiring constructor calls everywhere duplicates the type information already in the program. A syntax based on `let mut` would silently change the type of immutable buffers held by reassignable bindings. Choosing a common type for two incompatible concrete arguments would introduce implicit conversions. Use the receiver’s element type and allow context to fill missing information. Reading a later argument's type can require saving its instructions until the receiver has run.

## Compatibility

The new cases were previously rejected. User functions and methods keep their signatures. Both targets use the existing list, byte-array and view representations. Compiling one of these calls never requires a new runtime operation or a change to a host interface.

## Verification

Run the guide on Wasm and CPython. Compare implicit receivers with explicit constructors and type annotations across both call forms, orders of declaration, unused siblings and method namesakes. Test typed and untyped lambdas, nested collections, generic calls, unions, early returns, effects, bad indices, byte limits and snapshots. Confirm that both targets return fresh values to hosts.

## Follow-up

[RFC 0098](0098-checked-octets.md) also permits an `int` byte for `append` and `with_byte`. The index remains an `i32`.

[RFC 0097](0097-extend.md) adds `extend` for every element of a typed iterable. A single `append` always adds exactly one element.

## Decision and evidence

The [checker](../src/check/calls/updates.rs) chooses a receiver method or callable field before applying any prelude hints. [List element inference](../src/check/calls/values.rs) is shared with search. One revision preserves the list shape when a block binds a result from an overloaded call. Another keeps an early return in `[1n].append({ return; })` from changing `[1]` in an alternate branch to an `i32` list.

The [execution tests](../tests/conformance/append_context.rs) cover snapshots, exits, order of effects, type context and failure cases. [File modules](../tests/cli/modules.rs) and [order tests](../tests/order.rs) check lexical lookup, both call forms and the binaries for implicit and explicit types. [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs) exercise [the same exported functions](../tests/fixtures/append_context.goo) with host arrays, views and saved calls.
