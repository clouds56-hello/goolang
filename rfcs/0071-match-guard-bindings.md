# RFC 0071 · Conditional bindings in match guards

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Nested matches](0016-nested-matches.md), [pattern alternatives](0027-pattern-alternatives.md), [condition chains](0070-condition-chains.md)

## Problem

A match arm can recognize a command and bind an item name. Deciding whether that name has a price requires another lookup. A boolean guard can test whether the lookup succeeded, but the arm still needs the price. Repeating the lookup can repeat an effect. A nested match duplicates the fallback for an unavailable item.

## Guide

```rust
fn describe(line: str, prices: dict<str, i32>) -> str {
  match line.split(" ") {
    ["buy", item] if let Option::Some(price) = prices.get(item)
      && price > 0 => f"{item} costs {price}",
    ["buy", item] => f"{item} unavailable",
    _ => "expected buy and an item",
  }
}

fn main() {
  let prices = {"tea": 4, "coffee": 0};
  for line in ["buy tea", "buy coffee", "buy milk", "tea"] {
    println(describe(line, prices));
  }
}
```

```text
tea costs 4
coffee unavailable
milk unavailable
expected buy and an item
```

The guarded arm reads the price once. The second arm handles both a missing price and a zero price. Deleting the second arm while keeping a wildcard would send those orders to the syntax error message. Deleting both fallback arms would give a non-exhaustive match.

## Rules

- In `match`, an arm can have a guard of the form `pattern if let pattern = input => body`. Join boolean operands and conditional bindings with `&&` as in [RFC 0070](0070-condition-chains.md). Use parentheses around a disjunction or pipeline inside a chain.
- Match the subject against the arm pattern first. Evaluate the guard only after the pattern succeeds. The guard can use the names of the selected pattern alternative. Each successful test supplies bindings for the remaining tests and the arm body. Each conditional pattern must be able to fail.
- A failed test skips the remaining guard operands and the body. Continue with the next arm on the original subject. Keep effects on outer variables. Drop the arm's local bindings. A later arm can reuse the same names. A later binding inside a guard may also shadow an earlier name.
- Overlapping alternatives follow [RFC 0027](0027-pattern-alternatives.md). Select the first successful alternative once. Run at most one guard for this arm, even when another alternative could have supplied different values.
- Only unguarded patterns contribute to exhaustiveness. Check the usefulness of each pattern and alternative as usual. A conditional guard after a wildcard still needs an unguarded fallback. For example, `match v { x if let [n] = x => n }` requires an additional case such as `_ => 0`.
- The arm keeps ordinary result inference and tail-call rules. Propagation, return and loop control in guard expressions have their surrounding meanings. Captures keep values from the selected path.

## Design and compatibility

Rust [match guards](https://doc.rust-lang.org/reference/expressions/match-expr.html#match-guards) also allow conditional pattern tests. Goolang retains its own single evaluation rule for alternatives. A nested match is still useful when different failures deserve distinct messages. Keeping coverage independent of conditions avoids inferring facts from arbitrary calls and side effects.

Existing plain boolean guards retain their scope and evaluation order. The public Rust syntax field `Arm::guard` becomes a boxed slice of `Condition`. A slice of length zero represents an unguarded arm. The compiler can lower the entire construct to existing branches for both binary targets. No new keyword or host interface is needed.

## Decision and evidence

Reuse the [condition checker](../src/check/control.rs) after selecting the arm pattern. A guarded arm keeps a single success path and leaves the subject available for later patterns. The [type preview](../src/check/related/scopes.rs) follows guard bindings so a nested match can supply an element type to an adjacent empty list. It tracks mutability when narrowing. A standalone boolean guard and a standalone boolean `while` test both keep their original types.

The [language tests](../tests/conformance/match_guards.rs) cover defaults, inference, control flow and captures. The [host fixture](../tests/fixtures/match_guards.goo) exposes which tests ran for overlapping alternatives. See [bookings](../examples/bookings.goo) for two dependent lookups.

## Verification

Compare against nested decisions over successful, missing and rejected values. Cover overlapping alternatives, earlier unguarded arms, order of effects, guard-local captures, mutable names, union tests, nested destructuring, defaults, value-producing loop exits, deep tail calls and package permutations. Run all hosts and compare clean artifacts.
