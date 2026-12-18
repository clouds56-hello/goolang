# RFC 0131 · User-defined loop sources

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Generic data](0004-generic-data.md), [Comprehensions](0023-comprehensions.md), [Receiver methods](0057-receiver-methods.md), [File modules](0082-file-modules.md), [Uniform calls](0083-uniform-calls.md)

## Problem

A work shift has a start and an end. Its users often need each hour in turn. Having to choose the correct range at each call site leaks the representation and invites inconsistent handling of the last hour. A type author should be able to define the traversal once, in Goo.

## Guide

```rust
struct Shift { start: i32, end: i32 }

impl Shift {
  fn iter(self) -> range { self.start..self.end }
}

fn main() {
  let day = Shift { start: 8, end: 12 };
  let mut total = 0;
  for hour in day { total += hour; }
  println(total);
  println([hour for hour in day if hour % 2 == 0]);
}
```

```text
38
[8, 10]
```

Each loop asks the shift for its hours. The shift chooses an exclusive end. Twelve is outside this shift. A range stays compact, so a loop can stop after the first few values even for a long interval.

A function in scope can supply the same operation. For example, `fn iter(s: Shift) -> range { s.start..s.end }` works in place of the `impl`. If it lives in `hours.goo`, import it with `use hours::iter;`. Importing only `hours::Shift` leaves the free function outside the caller's scope.

An `iter` method returning `self` would make the loop ask the same question again. Return a built-in iterable, such as `self.start..self.end`. The compiler rejects a second implicit step.

## Rules

- Apply the rule to `for` statements and every `for` clause in a list, set or dictionary comprehension. Check the source expression first. It needs enough type information of its own. Preserve the existing rules for inline ranges, direct traversals and built-in sequences, including the field agreement check on tuples.
- If the static source type is a struct, enum or type parameter, call `source.iter()` with the already evaluated source. Use [uniform lookup](0083-uniform-calls.md). A receiver method has priority, then a local binding, a visible declaration or import, then a callable field. Respect access rules, overload selection and defaults. A bad argument count, type error or private method cannot cause a retry at a lower priority.
- Resolve `iter` in the scope of the source expression. A name introduced by this loop's pattern is visible only after iteration has started. Earlier bindings and enclosing loops are visible. Use ordinary lexical imports. A sibling file's helper can appear in a diagnostic without participating in lookup.
- Evaluate the source once. Read a mutable callback after evaluating the receiver, as in a written dot call. Invoke `iter` once on each entry into the loop, even if it supplies zero items. In nested comprehensions, later sources run once for each qualifying earlier row. Capture outer values at lambda creation as usual.
- The result must be a built-in iterable. Use the ordinary order for lists, homogeneous tuples, strings, binary sequences, views, ranges, sets and dictionary keys. Bind and test each row using the existing loop rules. Preserve labeled exits, early returns, failure propagation and the lifetime of captured values.
- Type parameters use the functions visible when checking the generic body. For example, `fn collect<S, T>(s: S, iter: (S) => [T]) -> [T] { [x for x in s] }` uses its callback even when a caller happens to pass a record with an `iter` method. A source declared as `Batch<T>` can instead use the method on `Batch`. The checker resolves the call before erasing type arguments.
- Limit the implicit call to loop sources. An `iter` method alone confers no indexing, slicing, length or other collection operations. Use `day.iter().sum()` to call the range operation. An explicit call remains available for choosing a different traversal.

## Alternatives and costs

Writing `source.iter()` everywhere is already possible and makes the call visible. Automatic lookup lets a module declare its own default traversal. It can run user code at loop entry, so the single evaluation point and lexical lookup are important. Searching for a chain of conversions would require a stopping rule, cycle handling and additional implicit effects.

A step-by-step iterator could compute each item on demand. This proposal supports existing iterables as results and leaves a separate iterator state protocol open. A method constructing a list still pays for that list even on early exit.

## Compatibility

Previously valid loop sources keep their rules. Existing identifiers named `iter` remain ordinary names. A default expression containing a loop can now depend on an earlier parameter called `iter`. The compiler can pass that parameter to a private initializer even when the loop ultimately uses a built-in sequence. No public signature, syntax tree, memory layout or bytecode format changes.

## Verification

Compare implicit loops with written dot calls, inspect source evaluation order, and test aliases, lexical shadowing, pattern bindings, generics, defaults, errors and dependency privacy. Shuffle file and declaration order. Check very large ranges with early exits, Unicode, closures after collection, nesting and type size limits on both targets.

## Open questions

Should generic signatures be able to require iteration without accepting an explicit callback? How should a source with a custom step function expose an unbounded stream? Both questions are independent of accepting one ordinary call here.

## Decision and evidence

The prototype matched the explicit dot call for all 1,918 newly accepted programs in a 135,754-program comparison. All 29,209 earlier successes retained their binary fingerprints. A lexical function named `iter` takes precedence over a callable field, as it does in a written dot call. A method still takes precedence over both.

Keep one call and reuse the normal traversal of its result. The [delivery schedule](../examples/shifts.goo) shows how this keeps the meaning of a shift in one place. The [execution tests](../tests/conformance/iterable.rs) cover effects, default expressions, captures and generic arguments. The [package tests](../tests/cli/modules.rs) check import hints and dependency privacy. The [host fixture](../tests/fixtures/iterable.goo) tests early exit from a large range and closures retained after the loop.
