# RFC 0093 · Type context for set and dictionary operators

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Dictionaries and sets](0010-keyed-collections.md), [Structural equality](0024-value-equality.md), [List operators](0048-list-operators.md), [Indexed updates](0080-indexed-updates.md), [Set predicates](0092-set-relations.md)

## Problem

The declaration `let mut ids: set<int> = {1, 4};` already tells us how wide the integers are. Writing `ids |= {2, 6};` still infers a `set<i32>` on the right and fails. A merge such as `shows |= {"Hall": []};` also loses the value type declared on `shows`. Users have to repeat the type in a temporary declaration.

## Guide

```rust
fn main() {
  let mut shows: dict<str, [str]> = {};
  shows |= {"Loft": ["Kai"], "Hall": []};
  let schedule = {} | shows | {"Hall": ["Jo"]};
  println(shows["Hall"], schedule["Hall"]);

  let mut ids: set<int> = {1, 4};
  ids |= {2, 6};
  ids -= frozenset([4, 6]);
  println(ids, set() | ids, ids <= {1, 2, 3});
}
```

```text
[] ["Jo"]
{1, 2} {1, 2} true
```

The list for the hall receives its element type from `shows`. The empty dictionary in the next merge can use the same type. Updating `schedule` leaves `shows` intact. The integer literals in both set updates use `int`, and the result stays a `set<int>` even when the right operand is a `frozenset<int>`.

A stored `set<i32>` still cannot merge with `ids`. Give its declaration the same element type, or convert its elements explicitly. With `set() | set()` neither operand provides an element type. Write `let initial: set<str> = set() | set();` to supply one.

## Rules

- Use context for dictionary merge (`|`) and set union (`|`), intersection (`&`), symmetric difference (`^`) and difference (`-`). The result of a set operation keeps the left operand's set kind. A `set<T>` can combine with a `frozenset<T>`. Two dictionaries must agree on both key and value types.
- An expected collection result can supply the operand types. A bare set literal can use the expected result kind on the left. An explicit constructor or an existing binding keeps its own kind. In the absence of an expected result, a bare set literal defaults to `set`, including when its other operand is a `frozenset`.
- An independently typed operand can supply missing context to a literal, comprehension, constructor, conditional or nested operation on the other side. Use this rule for equality and inequality as well as set subset and superset comparisons. A boolean comparison result supplies no element type. Do not choose between multiple compatible collection results solely by their order.
- A merge may obtain different parts of its type from the two operands. In `{1n: []} | {2: [3n]}` the first key supplies `int` and the second value supplies `[int]`. Unsuffixed integers and binary literals retain their usual defaults where no stronger evidence exists. A conflict between already typed values remains an error.
- Pass context through nested constructors and result expressions, including calls written with a dot. A typed set can guide keys from a dictionary, and a typed dictionary can guide an input of pairs. A call with a known result kind, such as `frozenset()`, can distinguish two set kinds in a result union. A bare literal can take either kind.
- `{}` can stand for an empty dictionary in a dictionary context. Use `set()` or `frozenset()` for an empty set. Keep the usual key checks. Do not convert the contents of a stored collection implicitly.
- The corresponding compound assignment uses the destination type, including for an indexed update. As with other [compound assignments](0080-indexed-updates.md), evaluate the destination and any index once. Read the old value before evaluating the right side. Store the updated value only if both operations succeed.
- Preserve left-to-right evaluation even when the right operand supplies type information to the left. Earlier snapshots and captured values keep their original contents. The ordinary integer, list, text and boolean operations and the [uniform call rules](0083-uniform-calls.md) are unchanged.

## Alternatives and costs

Explicit temporary variables work but make the same update require more declarations than a plain assignment. Requiring both operands to have the same set kind would reject existing expressions. Preserve the distinction between the set kind and its member type when passing context. The checker can need to inspect one operand in advance. Avoid running expressions twice or predicting the result of an ambiguous overload.

## Compatibility

This change targets expressions missing type information. Keep all existing operator spellings and precedence, GC semantics and host layouts. No new runtime operations are required.

## Verification

Compare inferred expressions and explicit equivalents across file orders and all four output formats. Cover empty operands on both sides, both set kinds, dictionary merge order, callbacks and byte-array values, result unions, aliases, local and indexed updates, and rejected stored types. Test evaluation and early exits with effects on both sides. Check integer and list operations independently and compare Wasm and all supported CPython versions.

## Open questions

There are no open questions for this change.

## Decision and evidence

Use the written result type when available and allow partial evidence from both operands to meet. Passing the entire left-hand set type to a right-hand constructor would have rejected a `frozenset` input to a `set` update. Keeping the constructor's kind and passing just the member type preserves mixed operations. A preview can retain an outer collection for receiver lookup while leaving an overloaded element unresolved.

The [running examples](../tests/conformance/keyed_operators.rs) cover nested constructors, effects and early exits. The [checker](../tests/check.rs) rejects conflicting stored types. [Module tests](../tests/cli/modules.rs) and [artifact comparisons](../tests/order.rs) cover both call forms, lexical imports, overloaded inputs and unrelated siblings. [Host checks](../tests/fixtures/keyed_operators.goo) exercise native set kinds, dictionary order and saved snapshots on [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs). The [pickup example](../examples/pickup.goo) follows a change to a dispatch sheet.
