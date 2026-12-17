# RFC 0102 · Shared parameter types in overloaded calls

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Overload selection](0007_union_dispatch.md), [Byte literals](0014_contextual_byte_literals.md), [Named arguments](0043_named_arguments.md), [Default parameters](0044_default_parameters.md), [Callback context](0046_callback_context.md), [Result context](0049_result_context.md), [Uniform calls](0083_uniform_calls.md), [Argument context](0099_argument_context.md)

## Problem

Adding a second overload can take away the element type of `[]` even if both declarations require `[int]` in that position. The same happens to a callback whose parameter types are identical in every signature. Calling an overloaded method through a dot or an ordinary function call should give the same answer.

## Guide

```rust
struct Cart { subtotal: int }

impl Cart {
  multi fn sum(self, extras: [int], discount: int) -> int {
    self.subtotal + extras.sum() - discount
  }
  multi fn sum(self, extras: [int], code: str) -> int {
    let discount = if code == "SAVE" { 3n } else { 0n };
    self.subtotal + extras.sum() - discount
  }
}

multi fn update(price: int, apply: (int) => int) -> int { apply(price) }
multi fn update(cart: Cart, apply: (int) => int) -> int { apply(cart.subtotal) }

fn main() {
  let cart = Cart { subtotal: 10n };
  let sum = (x: Cart, items: [str], code: str) => 99n;
  println(sum(cart, [], "SAVE"), cart.sum([3, 5], 2n));
  println(cart.update(n => n + 1), update(4n, n => n * 2));
}
```

```text
7 16
11 8
```

The two `Cart.sum` methods take priority over the local `sum` callback. Both take a list of `int` for the extras. The list can be empty and the numbers in `[3, 5]` can use the wider type. The last argument picks a coupon code or a numeric discount. Both `update` functions give `n` the type `int`.

If one overload needs `[int]` and another needs `[str]`, `[]` still needs an element type. Write `list::<int>()` or bind it with `let extras: [int] = [];`. A stored `[i32]` keeps its type.

## Rules

- Resolve the receiver and the lexical name first, including visibility, explicit imports, shadowing and qualification. Keep the existing priority of an inherent method in `sum(cart, ...)` and `cart.sum(...)`. A selected group that fails to match never falls back to a different name.
- Filter that group by explicit type argument count, accepted argument count and labels. Leave the single-signature rules of [RFC 0099](0099_argument_context.md) in place. With multiple candidates, inspect only parameters corresponding to supplied expressions. Align them by written position after resolving labels in each signature. Omitted defaults supply no evidence.
- For each argument independently, apply aliases, known owner arguments and explicit type arguments. Use a shared type only if every remaining signature gives this expression exactly the same fully determined type. An unbound parameter in any candidate, even one with the same spelling or index, prevents agreement. An enclosing function's own type parameter is already fixed in its body.
- A shared type can supply missing components, including empty collections, generic constructors and callback signatures. It can also provide the type of a literal whose usual default would fail, including `int` for an integer or `bytearray` for binary data. Use the usual rules for a unique union member. Keep a complete, independently matching argument and its arithmetic widths intact.
- Do not use a different argument's apparent type to remove candidates when computing this context. Competing declarations cannot use the expected result to settle a tie. After checking all inputs, use the existing applicability, specificity, omitted-default and ambiguity rules. Independently typed values retain their types.
- Use a bounded, read-only preview that shares 65,536 steps across the arguments of a call. Inspect the first reachable result before merging alternatives. When an earlier component is missing, account for ordinary inference from related values. A typed callback can supply its own result type. An untyped callback can still need the shared signature even if a later lambda has explicit parameters. An inconclusive preview leaves the expression to ordinary checking. Avoid speculative lowering. Evaluate each supplied argument once in source order, followed by the selected declaration's defaults in parameter order. Keep guard narrowing, captures, early exits and `?` in their original positions.
- Use the existing direct call representation for Wasm and CPython. No runtime search or new syntax is required.

## Alternatives and costs

A caller can always spell out the element type or annotate the lambda. Requiring this whenever a library adds another overload makes a source edit necessary even where the declarations agree. Trying each candidate separately would multiply the cost of checking nested calls and complicate lexical captures and control flow. Computing agreement takes a comparison across the remaining signatures at each written argument.

Applying a shared type unconditionally has a cost too. When a common parameter has type `int`, an existing argument `2147483647 + 1 + 0n` is already an `int`. The first addition wraps in `i32`. Giving the whole expression a new width would silently change the value from `-2147483648` to `2147483648`.

## Compatibility

This extends the rule for multiple declarations in [RFC 0043](0043_named_arguments.md). Preserve valid calls, including overloads distinguished by `bytes` and `bytearray` or by `i32` and `int`. Preserve package boundaries, the meaning of named arguments, output formats and host signatures. An argument with a clear type can still be written explicitly.

## Verification

Run the guide and compare direct, dot and qualified calls against explicit types. Reorder declarations and package files, introduce unrelated methods and use block imports. Cover disagreement, ambiguity, defaults, reordered labels, constructor results, methods on generic owners, aliases, integer widths, binary snapshots, scope narrowing, callback captures and exits. Verify the work and stack limits and compare every supported binary format.

## Open questions

Should a shared callback input type help when the candidates disagree on the callback result? This proposal requires agreement on the entire parameter. Type information from other supplied arguments could also narrow candidates in a future design.

## Decision and evidence

Proposed in response to the open question in RFC 0099. The original compiler rejects the empty list in the guide. The explicit spelling yields the two expected lines on both targets. The arithmetic example above reproduces the risk of changing an independently typed input.

Implemented agreement on complete parameter types after aligning supplied arguments in the [direct call checker](../src/check/calls/direct.rs). The [shared preview](../src/check/related/arguments.rs) protects width-sensitive expressions and keeps an ordinary branch's narrower result until the chosen call widens it. Review found that merging callback signatures too soon could hide an untyped parameter. Always supplying the common type could also change code for an already typed callback with a `match` body.

The [conformance tests](../tests/conformance/shared_parameters.rs) cover the guide, generic owners, fixed parameters, effects, defaults, early exits, guards, numeric widths and snapshots. The [checker tests](../tests/check.rs) exercise conflicting signatures, ambiguous labels and the work limit. The [module tests](../tests/cli/modules.rs) and [order tests](../tests/order.rs) check receiver priority, imports, labels and equivalent output in all four formats. Try [the canteen](../examples/canteen/src/main.goo) for a multi-file example.
