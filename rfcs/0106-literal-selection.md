# RFC 0106 · Result types for literal indexes and tuple fields

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Contextual byte literals](0014-contextual-byte-literals.md), [Related literals](0029-related-literals.md), [Callback context](0046-callback-context.md), [Dictionary projections](0091-dictionary-projections.md), [Shared parameter types](0102-shared-parameter-types.md), [Named callbacks](0105-named-callbacks.md)

## Problem

A caller can write `let names: [bytearray] = [b"goo", b"tea"];` and edit a copy selected from `names`. Writing `let mut name: bytearray = [b"goo", b"tea"][slot];` used to lose the annotation at the bracket. This happens with empty collections and callbacks as well. A call to `[tag].get(0)` could use an expected `Option<(i32) => str>` while `[tag][0]` could not use `(i32) => str`.

## Guide

```rust
multi fn tag(n: i32) -> str { f"R{n}" }
multi fn tag(text: str) -> str { text.upper() }

fn main() {
  let slot = 0;
  let mut name: bytearray = [b"goo", b"tea"][slot];
  name[0] = 71;
  let numbers: [int] = {"reserve": []}["reserve"];
  let label: (str) => str = (900, tag).1;
  println(name.decode(), numbers.append(12).sum(), label("ok"));
  println(", ".join([2, 3].map([tag][slot])));
}
```

```text
Goo 12 OK
R2, R3
```

The list holds editable byte arrays. The dictionary stores lists of arbitrary-precision integers. In the tuple, only the second field needs a callback type. The final `map` knows it will pass an `i32`, so the list of functions can use the other `tag` overload.

If you already wrote `let names = [b"goo", b"tea"];`, the elements have type `bytes`. Use `bytearray(names[slot])` to make an editable copy, or give `names` the type `[bytearray]` when declaring it.

## Rules

- A required index on a list literal may use the expected result as context for the list's element type. For a dictionary literal it can guide the values. Check the keys independently and check the lookup key against the resulting dictionary. The same rule applies to list and dictionary comprehension outputs. An empty dictionary still needs its key type.
- A numeric projection on a tuple literal may guide only that field. All fields still need valid types. Check choices in a chain such as `[[b"ok"]][0][0]` from the selected result back to the corresponding literal. Parentheses are transparent. Keep unrelated functions, methods, fields and previously bound values independent of this context.
- Use the usual contextual rules for `int` and `bytearray` literals, missing components, unique union members, functions and lambdas. A callback consumer may supply its known inputs even when its result is still unknown. A list or dictionary still has one value type for every index. Never select an overload by evaluating the index or inspecting a runtime value.
- Keep existing [peer inference](0029-related-literals.md) when its type satisfies the result. For example, `let data: [i32] | [int] = [[], [1]][0];` gets its element type from `[1]`. With no such evidence, `let data: [i32] | [int] = [[]][0];` still needs an explicit type such as `list::<int>()` for the inner list. Ordinary inference also decides the key type in a dictionary. Preserve the selected value's actual type during construction. Apply any remaining union conversion to the result of the selection.
- A set literal can use a `frozenset` annotation, including when every remaining overload agrees on that parameter type. A stored `set` still needs an explicit conversion. Neither kind supports indexing.
- Preserve the types of expressions that already fit, including their arithmetic widths. For example, `let n: int = [2147483647 + 1 + 0n][0];` gives `-2147483648`. The first addition wraps at `i32` width before the final addition produces an `int`.
- Evaluate the entire base once in source order, then the index once. An early exit in any element skips the index. Preserve duplicate key handling, missing-key errors, bounds checks, receiver priority and callback capture. Empty inputs still check their output expressions. Use the same compile-time type and preview limits. No additional runtime conversion, data format or GC operation is needed on either target.

## Alternatives and costs

An intermediate typed binding makes the collection type explicit. This remains useful when several unknown fields or key types need guidance. Selecting only the literal at a constant index would skip type checks on other elements and could change the effects of constructing the collection. Context for arbitrary accessors would require a separate rule for user-defined calls and method resolution.

## Compatibility

This extends context for literal expressions. Existing well-typed selections must keep their results. An incorrect index or missing key still fails at runtime when its collection type is known. To choose a different representation for a stored element, convert it explicitly.

## Verification

Compare the guide with typed intermediate values and run both targets. Test dynamic indexes, keys, tuple fields, callbacks, nested projections, comprehensions, union membership, bytes, integer limits and lexical shadowing. Check effect order, GC, bounds and missing keys. Compare valid programs and output bytes against the prior compiler. Exercise type expansion and stack limits.

## Open questions

Leave inference of missing dictionary key types from a required index and propagation through arbitrary user-defined return values to later proposals.

## Decision and evidence

Adopted after local review. Follow direct projections through literal syntax. Use a read-only preview to preserve the type of an already complete expression and honor the types supplied by later items. This keeps the behavior of annotated callbacks, integer overflow and union conversions stable. The [badge printer](../examples/badges.goo) uses this rule to edit a selected template.

The [execution tests](../tests/conformance/literal_selection.rs) cover computed indexes, duplicate keys, lexical callbacks, comprehension bindings, byte views, early exits and failures. The [checker tests](../tests/check.rs) exercise ambiguous and missing names, wrong keys and independently typed values. The [package test](../tests/cli/modules.rs) distinguishes a selected callback from a direct method call. The [order tests](../tests/order.rs) compare application and test artifacts with explicit types, and the [Wasm fixture](../tests/fixtures/literal_selection.goo) checks the lifetime of one callback selected from 16,000.

The first prototype changed the return width of an independently typed lambda and overrode useful peer evidence. After correcting both, an 18,760-program comparison kept the artifacts of all 17,480 earlier successes and accepted 648 new cases. A separate comparison matched 2,340 inferred programs to their explicit controls across Wasm and all three CPython formats.
