# RFC 0017 · Conditional bindings

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Destructuring](0015-destructuring.md), [nested match patterns](0016-nested-matches.md)

## Problem

An optional lookup often has only one interesting outcome. A loop consuming a sequence of optional values needs a separate test and extraction, or a match with a manual exit. Both can share the same pattern language as `match`.

## Guide

```rust
fn main() {
  let items = [("teal", 2), ("red", 1), ("gold", 3)];
  let mut index = 0;
  let mut total = 0;
  while let Option::Some((name, count)) = items.get(index) {
    index += 1;
    if count == 1 { continue; }
    println(name, count);
    total += count;
  }
  let label = if let Option::Some((name, 1)) = items.get(1) {
    name
  } else {
    "unknown"
  };
  println(label, total);
}
```

This prints

```text
teal 2
gold 3
red 5
```

`if let x = value { println(x); }` always succeeds. Use `let x = value;` for unconditional binding, or use a pattern that can fail, such as `Option::Some(x)`.

## Rules

- Write `if let pattern = expression { ... }` with an optional `else`, including `else if let`. The result and branch types follow ordinary `if` rules. With no `else`, the body must yield unit or leave control flow.
- Evaluate the subject once before introducing bindings. Test the same patterns as in `match`. Enter the successful branch with all names in scope. On failure enter the alternative in the outer scope. Neither branch exports the new bindings. A typed pattern tests a member of a union. Enclose a struct literal immediately before the branch body in parentheses.
- `while let pattern = expression { ... }` evaluates its input at the start of every iteration, including the last failed test. A mismatch exits immediately. Each success introduces fresh bindings for the body. `continue` requests a new input and `break` exits without requesting another. Return and propagation keep their surrounding function semantics.
- Require a pattern that can fail for the static input type. A test for the sole variant of an enum always succeeds unless a field introduces another test. A simple wildcard or destructuring binding is unconditional. Give a diagnostic at the pattern.
- Use the shared pattern checker and structured branches on both targets. Captures remain snapshots, assignments require `mut` and new locals are garbage collected normally. Preserve ordinary boolean conditions and existing `is` narrowing.
- Conditional guards or chained bindings are outside this proposal. A nested `if` can inspect a successful binding.

## Alternatives and costs

A two-arm `match` works well for two significant cases. An optional side effect still needs an explicit empty arm. A manual loop with `break` and `continue` duplicates the extraction step and makes the order of input evaluation less evident. Conditional syntax adds grammar, while sharing all pattern and result typing with existing constructs.

## Compatibility

No new keyword or target representation is needed. The grammar formerly rejected `let` inside a condition. Ordinary declarations and `for` loops retain their binding rules.

## Verification

Exercise the guide, lookup effects, typed unions, nested choices, loops with `continue` and `break`, closure captures, mutable names, propagation, return positions and failed pattern diagnostics. Check package order and both emitters.

## Decision and evidence

Adopt conditional bindings with the existing pattern checker. This keeps loop tests and branch bindings consistent with `match`. The [execution suite](../tests/conformance/conditions.rs) tests the guide, repeated effects, captures, propagation, nested loops and tail calls. [Diagnostics](../tests/patterns.rs) cover unconditional tests, incompatible types and leaked names. The [readings example](../examples/patterns.goo) combines both constructs.
