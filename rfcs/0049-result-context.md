# RFC 0049 · Inferring type arguments from a call's result

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Explicit type arguments](0019-explicit-type-arguments.md), [union context](0028-union-context.md), [related literals](0029-related-literals.md), [callback context](0046-callback-context.md), [list operators](0048-list-operators.md)

## Problem

A generic function can make an empty list of any element type. In `let xs: [int] = page();` the caller has already said which element type it needs. Requiring `page::<int>()` repeats that information. A wrapper can also hide the context that would normally let a byte literal initialize a managed buffer.

## Guide

```rust
fn main() {
  let data: bytearray = keep(b"goo");
  let numbers = [2n, 5n];
  let empty: [int] = page();
  let selected = page([]) + numbers;
  let chunks: [bytearray] = page([b"a", b"b"]);
  let larger: int = apply(change: n => 1 << n, value: 65);
  println(data, empty, selected);
  println(chunks, larger);
}

fn keep<T>(value: T) -> T { value }
fn page<T>(items: [T] = []) -> [T] { items }
fn apply<T, U>(value: T, change: (T) => U) -> U { change(value) }
```

The program prints

```text
bytearray(b'goo') [] [2, 5]
[bytearray(b'a'), bytearray(b'b')] 36893488147419103232
```

The type of `numbers` supplies the missing element type in `page([]) + numbers`. In `apply`, the result annotation gives the lambda the result type `int`. The named argument `value` gives `n` the type `i32`.

Writing `let xs = page();` leaves the element type unknown. Give the binding a type as above or use `let xs = page::<int>();`. An existing `bytes` value keeps its type. Use `bytearray(value)` to copy it into a buffer.

## Rules

- Consider declared function calls, including imports, method syntax, pipes, named arguments and omitted defaults. Apply the existing arity, explicit type argument and label checks first.
- When one signature remains and the call omits explicit type arguments, match its declared result against the expected type before checking arguments. Infer by structure, including repeated parameters, nominal type names and nested function positions. Use a match only if the whole result fits. A caller's type parameters are fixed types.
- For an expected union, use a binding only if exactly one member matches. Thus `[int] | str` can supply the element of `page()`. In `[int] | [str]`, either member fits. Leave inference to the arguments or require explicit types. A result consisting of a bare parameter can match every member.
- Use the bindings as context for the written arguments. Infer other parameters from those arguments as usual. Keep the [named argument](0043-named-arguments.md) and [default value](0044-default-parameters.md) rules. Evaluate once in source order, followed by omitted defaults in declaration order. Check the final result in its original context.
- The bounded preview of related expressions may use a known result shape, such as `[T]`, before it knows every element type. Only complete, valid types can become hints. A preview never evaluates a call or selects between competing signatures. It can follow block bindings and branches in a named argument. An aggregate operand of `==`, `!=` or list addition can supply missing context in either order.
- An explicit specialization always fixes the type arguments. Competing signatures keep the existing argument-based dispatch. Function references keep the `name::<T>` spelling. A call with insufficient evidence is an error.

## Alternatives and costs

Requiring explicit type arguments makes the same list literal need extra type information whenever a function wraps it. Searching all possible overload results would make a surrounding annotation change which function runs. Matching one signature keeps type checking local and avoids rechecking arguments.

## Compatibility

The syntax, function bodies, calling conventions, garbage collection and data layouts are unchanged. Context can now reach literals inside generic calls, including empty collections, unsuffixed integers and binary literals. Use a typed local or explicit specialization to pin a particular type. There is no runtime type argument on either target.

## Verification

Run the guide and compare the code with explicit specializations. Exercise generic callers, nested results, aliases, collection elements, list operators, defaults, named arguments, methods, pipes, imports, callbacks, early exits and source order. Reject conflicts, unsolved parameters, ambiguous unions and attempts to use results to break overload ties. Shuffle files and declarations and compare both application and test outputs for Wasm and all supported CPython versions.

## Decision and evidence

Share structural matching with constructors. Matching a single signature gives empty literals and defaults useful context while preserving ordinary overload selection. A first version knew too little about a generic result to recognize a list operand on the left. Keeping an incomplete shape inside the preview lets a typed operand on either side supply its missing element type.

The [execution cases](../tests/conformance/result_context.rs) cover the guide, nested types, method syntax, named arguments, shadowing, callbacks, early exits and evaluation order. The [diagnostics](../tests/specialization.rs) exercise fixed caller parameters, unresolved defaults, explicit conflicts and overload ties. The [package comparisons](../tests/order.rs) cover reordered definitions, imported defaults and identical application and test outputs for explicit and inferred specializations. The [history example](../examples/history.goo) gives an empty input its type through the returned page.
