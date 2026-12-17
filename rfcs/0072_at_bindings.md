# RFC 0072 · Whole-value bindings in patterns

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Destructuring](0015_destructuring.md), [pattern alternatives](0027_pattern_alternatives.md), [list patterns](0038_list_patterns.md), [lambda patterns](0050_lambda_patterns.md), [match guards](0071_match_guard_bindings.md)

## Problem

A program that inspects a pair and returns it unchanged often rebuilds the pair from its fields. A match on one record field can require repeating a lookup to keep the entire record. Both operations already have the original value available at the point of the test.

## Guide

```rust
fn main() {
  let rows = [[3, 4], [8], [5, 12]];
  if let Option::Some(point @ [x, y]) = rows.get(0) {
    println(point, x * x + y * y);
  }
  let pairs = [entry for entry @ (i, row) in rows.enumerate(1)
    if i > 1 && let [a, b] = row && a < b];
  println(pairs);
  match rows[1] {
    row @ [n @ (7 | 8)] => println(row, n),
    _ => println("other"),
  }
}
```

```text
[3, 4] 25
[(3, [5, 12])]
[8] 8
```

Here `point` names the list inside `Option::Some`. The comprehension can keep the original enumeration pair while testing its index and row. In the last pattern, `n` is the number and `row` is the list containing it.

Use `n @ (7 | 8)` to select either number. In `n @ 7 | 8` the second branch is missing `n`. Every alternative must provide the same names.

## Rules

- Allow `name @ pattern` and `mut name @ pattern` in pattern positions. Require a name on the left. Use `_` alone to discard a value. Multiple `@` operators group from the right. A name on the left cannot appear again inside that pattern.
- The binding receives the entire input at its position. Test the pattern on the right against the same value. The inner pattern determines which inputs match. A successful match introduces the whole binding alongside the inner names, with identical visibility. The subject runs once.
- `@` binds more tightly than a type annotation or `|`. In a test on a union, `n @ 7: i32` names the `i32` member. In `original @ (n: i32)`, `original` keeps the union and `n` names the member. Parentheses can also group alternatives. Each alternative retains the existing name, type and mutability checks.
- In a `let` declaration without `else`, a `for` binding, a comprehension generator or a lambda parameter, the inner pattern must be unconditional. An ordinary declaration or lambda parameter annotation describes the whole input. Use parentheses around a patterned lambda parameter list. Lambda parameters remain immutable.
- In `match`, guards, conditional bindings and `let ... else`, use the existing tests, order and coverage rules. A wrapper cannot make an unconditional test refutable. A failed match introduces no bindings. A list rest keeps its own `..name` syntax.
- Mutability belongs to each name independently. Assigning a new value to one name leaves every other binding unchanged. Captures and garbage collection follow the existing rules. A whole binding on a direct traversal gives a list in the traversal's logical order.

## Alternatives and costs

The [Rust pattern syntax](https://doc.rust-lang.org/reference/patterns.html#identifier-patterns) gives a name to the input of a nested test. A second `let` can achieve this for a known tuple. With a refutable pattern it can require a second branch. Rebuilding a record by hand also requires all its fields. Giving a name to a whole direct traversal can require materializing its rows. Keep projection work on the successful path and reuse the ordinary projection cache.

## Compatibility

The lexer previously rejected `@` outside literals and comments. Expressions and operator precedence are unchanged. The Rust syntax API adds a `PatternKind::At` variant. Both binary targets can use existing bindings and pattern tests. Package ordering stays unchanged.

## Verification

Run the guide and programs with equivalent manual bindings. Check declarations, alternatives, literals, typed union members, nested lists, variants, direct traversal rows, guards, early exits, shadowing, mutation, closures, collectable values and duplicate names. Verify coverage, refutability, diagnostics, stack limits, shuffled declarations and both sets of binary artifacts.

## Decision and evidence

Adopt `@` for whole-value bindings. The [checker](../src/check/patterns.rs) associates each name with its path and type. The existing test plans handle coverage, alternatives and union members. The [traversal code](../src/check/traversal.rs) packs a synthetic pair at most once per projection, including when both a parent tuple and that pair have names.

The [guide and execution tests](../tests/conformance/at_bindings.rs) exercise the scope and grouping rules and a failed match on a billion rows. The [projection tests](../tests/patterns.rs) check the number of calls and tuples. The [host fixture](../tests/fixtures/at_bindings.goo) compares overlapping alternatives and keeps closures across collection. The [route example](../examples/legs.goo) includes equal distances and coordinates at both `i32` limits.
