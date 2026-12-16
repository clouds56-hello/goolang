# RFC 0026 · Early exits from pattern bindings

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Destructuring](0015-destructuring.md), [conditional bindings](0017-conditional-bindings.md)

## Problem

A function that looks up a pair, tests a flag and extracts a count often returns immediately for missing or disabled rows. Nested `if let` blocks push the useful work deeper into the function. Loops have the same problem when invalid rows should skip the current iteration.

## Guide

```rust
fn selected(rows: [(bool, int | None)], index: i32) -> int {
  let Option::Some((true, value)) = rows.get(index) else { return 0n; };
  let n: int = value else { return 0n; };
  n
}

fn main() {
  let rows: [(bool, int | None)] = [(true, 8n), (true, None), (false, 4n)];
  println(selected(rows, 0), selected(rows, 1), selected(rows, 2), selected(rows, 3));
  for row in rows {
    let (true, count: int) = row else { continue; };
    println(count);
  }
}
```

This prints

```text
8 0 0 0
8
```

In `let Option::Some(x) = item else { println("missing"); };` the failure branch can fall through with no value for `x`. Add `return;` after logging in a unit function, or use `if let` to give the binding a narrower scope.

## Rules

- Write `let pattern = expression else { ... };` inside a block. The braced failure block and final semicolon are required. A complete `if` expression may appear as the initializer.
- Use the same refutable patterns as `if let`. A typed pattern, including the outermost `let n: int = value else { ... };`, tests a union member. The initializer is checked independently. Ordinary `let n: int = value;` keeps its contextual type annotation.
- Evaluate the initializer once in the previous scope. On success, introduce all names for the remainder of the enclosing block. The usual shadowing, `mut` and capture rules apply.
- On failure, run the block in the previous scope. The block must leave control flow on every path. The checker accepts `return` and, inside a loop, `break` or `continue`. It also accepts a conditional or exhaustive match whose branches all exit. A call returning unit or an expression yielding a fallback value fails this check.
- Lower to the existing pattern tests and structured branches on both targets. Only project fields after the enclosing tests succeed. Loop exits target the nearest loop. A returned call retains its tail position.

## Alternatives and costs

An `if let` with an explicit `else` already handles a success value and a fallback. Early exits make the bindings available to later statements at the cost of a second use for the colon in a declaration. Keeping typed patterns consistent with `if let` lets a function narrow a union with the same syntax in either form.

## Compatibility

Previously valid declarations keep their behavior. The new form uses existing tokens and needs no changes to packages, garbage collection or target interfaces.

## Verification

Run the guide and test evaluation order, shadowing, nested patterns, mutable captures, early loop exits, tail calls and error propagation on both targets. Reject unconditional patterns, non-exiting branches, out-of-scope names and invalid control flow. Check package permutations.

## Decision and evidence

Use the existing conditional pattern checker and block exit analysis. This lets `if let`, `while let` and `let ... else` agree on which tests can fail. The [execution tests](../tests/conformance/conditions.rs) run this guide and cover shadowing, captures, effects, propagation, nested exits and tail calls. The [diagnostic tests](../tests/patterns.rs) check scope, refutability, source locations and fallthrough. The [order test](../tests/order.rs) moves a lookup with an early exit across package files.
