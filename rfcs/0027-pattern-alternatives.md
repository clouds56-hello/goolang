# RFC 0027 · Pattern alternatives

**Status** Implemented, extended by [0138](0138-exhaustive-bindings.md)
**Opened** 2026-12-16
**Related work** [Nested match patterns](0016-nested-matches.md), [conditional bindings](0017-conditional-bindings.md), [early exits](0026-let-else.md)

## Problem

Two event variants may carry the same data in different positions. Repeating a match arm for each variant duplicates the guard and the work that uses the data. A single pattern should also be able to test a field against several literals.

## Guide

```rust
enum Change { Add(str, int), Update(int, str), Remove(str) }

fn describe(change: Change) -> str {
  match change {
    Change::Add(key, n) | Change::Update(n, key) if n > 0 => f"{key}={n}",
    Change::Remove(key) => f"-{key}",
    _ => "unchanged",
  }
}

fn main() {
  let edits = [
    Change::Add("tea", 2n),
    Change::Update(3n, "coffee"),
    Change::Update(0n, "water"),
    Change::Remove("soda"),
  ];
  for edit in edits {
    println(describe(edit));
    let Change::Add(key, 2 | 3) | Change::Update(2 | 3, key) = edit else { continue; };
    println("restock", key);
  }
}
```

This prints

```text
tea=2
restock tea
coffee=3
restock coffee
unchanged
-soda
```

`Change::Add(key, _) | Change::Update(_, name)` cannot introduce a single set of names. Use `key` in both alternatives or use `_` in both.

## Rules

- Separate two or more patterns with `|`. Alternatives can occur at the top level of a match arm, in `if let`, `while let`, `let ... else` and comprehension guards, or inside another pattern. Ordinary declarations and loop bindings retain their existing unconditional forms.
- A colon still consumes a type, including any union bars. Group a typed alternative before the next bar, as in `(0: int) | None`. To test several literals in a single union member, write `(1 | 2): int`. Expression operators and ordinary type annotations retain their meanings.
- All alternatives in a group must bind the same names, with the same resolved types and mutability. Their source order and field paths may differ. Ignore `_`. A name may occur only once along any successful path.
- Evaluate the input once. Select the first matching alternative in source order within each group. The enclosing guard runs once with those bindings. If it fails, proceed to the next arm or skip that comprehension iteration. Do not retry the remaining alternatives. The body is shared. Captures, mutation and tail calls follow the ordinary pattern rules.
- An arm contributes to exhaustiveness only when unguarded. A later alternative that contributes no new input is unreachable, even within a guarded arm. For nested groups, a choice is useful if at least one combination containing it is reachable. Reject a conditional binding when the entire pattern covers its input type.
- Generate short-circuit tests on both targets. Read payloads only after the enclosing tag succeeds. Merge the selected bindings by name. Bound the static expansion for coverage before allocating combinations. A pattern with alternatives may expand to at most 4,096 combinations and 65,536 entries, counting every test and selected branch in every combination. Suggest splitting overly large groups. Keep the existing overall coverage work limit.

## Alternatives and costs

Separate arms can use different names and result expressions. They require repeating shared code and can run a guard more than once on overlapping patterns. Supporting only top-level alternatives would force the author to repeat outer types and unrelated fields. Nested choices require more coverage work, so only the analysis expands combinations. Runtime tests share enclosing tests and keep one copy of the guard and body.

## Compatibility

The syntax uses an existing token in pattern positions. No package or host layout changes are needed. Type names and aliases continue to resolve before checking bodies, independently of declaration order.

## Verification

Execute this guide, overlapping guards, reordered fields, union tests, nested choices, mutable captures, loops, comprehensions and tail calls on both targets. Compare coverage with independent enumeration of small inputs. Reject inconsistent bindings, unreachable alternatives, malformed syntax, incomplete matches and excessive expansion. Test deterministic builds under declaration and dependency permutations.

## Decision and evidence

Adopt ordered alternatives in every refutable pattern position. Sharing the guard gives an overlapping match a predictable effect count. [Execution tests](../tests/conformance/alternatives.rs) run the guide and exercise overlapping guards, nested choices, reordered names, loop captures and tail calls. [Checker tests](../tests/patterns.rs) compare nested coverage with independent enumeration and count generated comparisons, guards and bodies. The [readings example](../examples/patterns.goo) accepts measured and estimated events with one loop pattern.
