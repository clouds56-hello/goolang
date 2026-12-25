# RFC 0007 · Union conversion and overload selection

**Status** Implemented
**Opened** 2026-12-16
**Related work** [Expressions, data and dispatch](0002-language-core.md)

## Problem

Two overloaded functions can accept the same value without agreeing on the rest of their inputs. Counting union members alone can pick a winner even when each accepts some inputs the other rejects. A smaller union should also be usable anywhere all its members are accepted.

## Guide

```rust
type Cell = i32 | str | bool;
type TextOrNumber = str | i32;

multi fn size(x: Cell) -> i32 { 0 }
multi fn size(x: TextOrNumber) -> i32 {
  if x is str { x.len() } else { x }
}

fn describe(x: Cell) -> str {
  if x is i32 { "number" }
  else if x is bool { "boolean" }
  else { x }
}

fn main() {
  let name: TextOrNumber = "blue";
  println(size(name), size(9), describe(name), describe(true));
}
```

The output is `4 9 blue boolean`. The narrower overload handles numbers and strings. Calling `describe` widens the input union. Each type test removes a case from the following branch.

## Rules

- Normalize `T?` and `Option<T>` as `T | None`. Keep `None` last in tag order so adding it preserves every present tag. Collapse nested unions and repeated alternatives.
- A member enters a union implicitly. A union can widen to another if each of its members is present there. Preserve the active payload and translate its tag to the destination ordering. There is no implicit conversion between list, tuple or function types containing different unions.
- An `if x is T` test on an immutable binding gives the true branch a value of type `T`. The false branch sees the remaining members. One remaining member becomes a plain value. Use a direct test of a single member. Keep mutable bindings at their declared type.
- For each combination of argument types considered by [RFC 0307](0307-multiple-dispatch.md), select an overload as follows. First discard signatures that cannot accept them. A signature is more specific if the other would accept all of its parameter types together and the converse fails. Test this using member injection, union containment, and ordinary type parameter inference with one substitution shared by the whole signature. Use symbolic types for the candidate's own parameters.
- Choose a unique most specific applicable signature. Equal patterns, including equivalent renamings of generic parameters, are duplicate declarations. Incomparable best candidates are an error. A call with `1` to overloads accepting `i32 | str` and `i32 | bool | ()` is ambiguous. Neither the result nor source order breaks a tie.

## Alternatives and costs

Using declaration order breaks package semantics. Counting members is easy to implement but does not express the subset relation. Removing members at compile time sometimes requires translating discriminants at runtime.

## Compatibility

[RFC 0104](0104-public-overloads.md) allows a package to publish an entire group with `pub multi fn`. Local and imported groups use the same selection rules.

[RFC 0095](0095-nominal-type-order.md) corrects the union tag order for types with file-qualified names. Hosts using these tags should check `goo ir` when rebuilding.

Calls previously selected by union size alone can become ambiguous. Define an exact overload for the intersection. A wider annotation no longer forces a less specific overload. A generic overload accepting a list can now be distinguished from a general catch-all.

## Verification

Exercise the guide on both targets and permute declarations. Check that widening preserves all three scalar payloads, repeated type variables constrain multiple arguments, disjoint alternatives remain ambiguous, and explicit narrowing works across multiple branches.

## Decision and evidence

The [conformance suite](../tests/conformance.rs) runs the guide, checks tag translations and reverses the order of an overloaded program on both targets. The [checker suite](../tests/check.rs) covers ambiguous and duplicate signatures and rejects incompatible conversions.
