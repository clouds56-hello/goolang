# RFC 0070 · Chains of conditional bindings

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Conditional bindings](0017-conditional-bindings.md), [comprehensions](0023-comprehensions.md), [list patterns](0038-list-patterns.md), [union dispatch](0007-union-dispatch.md)

## Problem

Looking up a row, checking its shape and validating its fields often share a single fallback. Nesting three branches repeats that fallback. A loop that should stop on the first short row has to put part of its condition inside the body.

## Guide

```rust
fn main() {
  let rows = [[3, 4], [8, 2], [7], [5, 6]];
  let mut i = 0;
  while let Option::Some(row) = rows.get(i) && let [a, b] = row {
    println(i, a + b);
    i += 1;
  }
  let pairs = [(a, b) for row in rows if let [a, b] = row && a < b];
  println(pairs);
  if i > 0 && let Option::Some([n]) = rows.get(i) && n > 0 {
    println("unpaired", n);
  }
}
```

```text
0 7
1 10
[(3, 4), (5, 6)]
unpaired 7
```

The loop stops at the first row without exactly two values. The comprehension skips that row and continues looking for ascending pairs.

Write `if let Option::Some(n) = item && (n == 1 || n == 2)`. Writing `if let Option::Some(n) = item || n == 2` would use `n` on a path where the match failed. The compiler rejects that form.

## Rules

- In an `if`, `else if`, `while` or comprehension filter, join a conditional binding to other bindings or boolean expressions with `&&`. Write `let` for each pattern. Each pattern must be able to fail, as in [RFC 0017](0017-conditional-bindings.md). Use parentheses around a disjunction or pipeline inside a chain.
- Check every operand. At runtime visit operands from left to right once each, stopping on the first false result or failed match. Evaluate each subject before introducing its names. A name in a later pattern can shadow an earlier name. Duplicates within one pattern retain the existing diagnostic.
- The remaining tests and successful body can use the new names. A direct `x is T` in a chain narrows an immutable union binding in the same scope. The alternative and code after the conditional keep the outer names and types. A failure can have come from any operand. A lone type test retains its existing branch and continuation rules.
- A failed `while` test ends the loop. Each new attempt, including after `continue`, starts with the first operand and fresh bindings. In a comprehension, failure skips the current row. Success supplies bindings to later clauses and the output.
- Effects on outer variables persist even if a later operand fails. Capturing a binding in a lambda keeps the value at capture time. Ordinary `?` propagation, returns, loop exits, branch inference and tail calls keep their meaning. A conditional binding remains specific to condition positions.

## Alternatives and costs

Follow the left-to-right scope of Rust [if conditions](https://doc.rust-lang.org/reference/expressions/if-expr.html#chains-of-conditions) and [while conditions](https://doc.rust-lang.org/reference/expressions/loop-expr.html#while-condition-chains). Goolang can also use the same rule for comprehension filters. Consecutive `if` filters remain available there.

Nested branches can express the same tests. Copying an alternative into every failed test would duplicate code and type checking. Keep one common alternative and track success in a local. A loop can exit directly on any failure. Both targets already support these operations.

## Compatibility

Keep ordinary boolean expressions and their operator precedence. Preserve a single binding with a piped subject. A standalone boolean literal pattern on a compound boolean expression keeps matching the whole expression, including `if let false = a && b`. Use `if !a && b` to test the two facts separately. Parentheses around a subject keep its operators together. No new keywords, package order dependencies or target interfaces.

The Rust syntax API represents the tests of `ExprKind::If` and `StmtKind::While` as a boxed slice of `Condition`. Clients that inspected one condition should iterate this slice in evaluation order. The parser always produces at least one test. Comprehension guards already use a sequence.

## Decision and evidence

The [control flow checker](../src/check/control.rs) uses a shared success flag for `if` and early exits for loops. The [execution suite](../tests/conformance/condition_chains.rs) exercises chained tests and earlier Boolean and pipeline syntax. The [pattern tests](../tests/patterns.rs) count one fallback in a chain of 48 bindings. The [host fixture](../tests/fixtures/condition_chains.goo) records the operands evaluated before each short circuit. See [departures](../examples/departures.goo) for a loop with a time limit and optional platform assignments.

## Verification

Run the guide and compare both targets against equivalent nested code. Test effects and skipped failures, conditional mutations, typed unions, shadowing, destructuring, closure snapshots, comprehension order, labeled exits, result context, short-circuit propagation, default arguments and deep tail recursion. Verify diagnostics, declaration permutations, host calls after collection and clean builds.
