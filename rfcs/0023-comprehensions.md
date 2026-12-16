# RFC 0023 · Collection comprehensions

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Dictionaries and sets](0010-keyed-collections.md), [iteration](0011-ranges-and-buffers.md), [destructuring](0015-destructuring.md) and [conditional bindings](0017-conditional-bindings.md).

## Problem

Collecting selected results from nested loops currently means building a list through repeated copying, chaining several intermediate lists, or manually building a dictionary. Destructuring a row and checking an optional field should fit in one expression.

## Guide

```rust
fn main() {
  let rows = [("tea", 3), ("pear", 0), ("tea", 5), ("lime", 2)];
  let prices = {name: n for (name, n) in rows if n > 0};
  let labels = [f"{name}={n}" for (name, n) in prices.items()];
  let initials = {name[0] for name in prices};
  println(labels, initials);

  let cells = [(row, col) for row in 1..=3 for col in 0..row];
  println(cells);

  let wanted = ["pear", "tea", "lime"];
  let found = [n for name in wanted if let Option::Some(n) = prices.get(name)];
  println(found);
}
```

```text
["tea=5", "lime=2"] {"l", "t"}
[(1, 0), (2, 0), (2, 1), (3, 0), (3, 1), (3, 2)]
[5, 2]
```

`[x for x in 0..5 if x]` fails because a guard must be a boolean. Use `if x != 0`. After the closing bracket, `x` refers to its previous binding, if any.

## Rules

- Use `[value for pattern in input]` for a list, `{value for pattern in input}` for a set and `{key: value for pattern in input}` for a dictionary. A comprehension has one output expression or key-value pair and at least one `for`. There is no comma between clauses. Ordinary literals and blocks keep their existing grammar.
- Each `for` can have zero or more `if` guards and can be followed by another `for`. Iterate as nested loops from left to right. Evaluate an input once each time that loop is entered. Evaluate both bounds of a range once. The outermost input uses the enclosing scope.
- Inputs and iteration order follow ordinary `for`, including text, buffers, ranges, sets and dictionary keys. Use `.items()` for key-value pairs. A loop pattern is irrefutable and can destructure tuples and records. Names are fresh on each iteration, may shadow earlier names and never leak outside their comprehension. Closures capture the values of their iteration.
- Evaluate guards in order. A false guard skips the rest of the current iteration, including any nested inputs. An `if let` guard binds the matched names for later clauses and the output. A direct `if x is T` guard narrows an immutable union binding on the successful path.
- Evaluate the output only after every guard for that iteration succeeds. For a dictionary, evaluate the key first, then the value. Repeated keys retain their first position and last value. Sets use the existing equality and ordering rules. The result is eager.
- An expected collection type supplies hints to the result expressions, including numeric and byte literals, closures and empty collections. With no expected type infer the result from the output expressions even when the input is empty. A set comprehension in a `frozenset<T>` context yields a frozen set. Key restrictions match ordinary literals.
- A block in the output or a guard can return from the surrounding function. `?` propagates as usual. A `break` or `continue` in such a block targets the innermost active loop. The usual expression nesting limit includes nested generators. Comprehensions are runtime expressions.
- Lower to shared iteration and guard instructions. Grow the private result list as matches arrive. Collect keyed entries through existing table construction. CPython uses native lists and tables. Wasm preserves the length-prefixed list layout, including when its temporary storage grows. Allocation failures follow existing target limits.

## Alternatives and costs

Separate `map` and `filter` calls remain concise for one operation. A fused comprehension avoids materializing an intermediate list for every guard and offers a direct spelling for nested loops. Growing result lists may reserve unused capacity. Keyed results temporarily retain all accepted entries, including duplicates, until table construction. Lazy generators would need a protocol for suspension, lifetime and error handling.

## Compatibility

The syntax uses existing keywords and follows an expression where a literal would otherwise end or require a comma. No host types, imports or package rules change.

## Verification

Exercise the guide, dictionaries with repeated keys, pattern scope, type narrowing, captured locals, short-circuit effects and early exits. Reject invalid guards, inputs, keys, patterns, clauses and result annotations. Test empty, sparse and dense collections, nested ranges and collection during list growth. Compare reordered applications and tests on both backends, then verify an independent build.

## Open questions

Lazy iteration, separate generator values and explicit capacity hints can be considered later.

## Decision and evidence

Implemented with [shared loop and guard lowering](../src/check/control.rs) and [typed result construction](../src/check/collections/comprehension.rs). A prototype initially treated a compound statement followed by a `for` statement as a set comprehension. The parser now uses the loop body to distinguish the two. [Execution tests](../tests/conformance/comprehensions.rs) exercise both cases, bounds, captures and guards. [Wasm host checks](../tests/wasm.rs) verify growth using two million inputs and retention of 20,000 closures. [CPython checks](../tests/python.rs) verify the imported values. Try the [roster example](../examples/roster.goo).
