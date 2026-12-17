# RFC 0111 · Prelude functions as callbacks

**Status** Implemented, qualified references added by [0112](0112-qualified-callbacks.md)
**Opened** 2026-12-18
**Related work** [Python scalars](0009-python-primitives.md), [Callback context](0046-callback-context.md), [Uniform calls](0083-uniform-calls.md), [Shared parameter types](0102-shared-parameter-types.md), [Named callbacks](0105-named-callbacks.md)

## Problem

A list of words gives `map` enough information to check `word => len(word)`. Writing `words.map(len)` still reports an unknown name even though the same file can call `len(words)`. The missing piece is a way to give a prelude operation one callable signature.

## Guide

```rust
fn main() {
  let names = ["Ivy", "月", "Jo"];
  println(names.sorted_by(len));
  println(names.map(len));

  let parse: (str) => int = int;
  let batches = [["12", "3"].map(parse), ["5", "7"].map(parse)];
  let totals = batches.map(sum);
  println(" / ".join(totals.map(str)));
  println(totals.fold(0n, max));
}
```

```text
["月", "Jo", "Ivy"]
[3, 1, 2]
15 / 12
15
```

The sort key and the first `map` both pass a string to `len`. A string's length counts Unicode scalars. Each inner `map` parses a batch. The outer `map` passes a list of integers to `sum`. Finally, `fold` passes two integers to `max` on each step.

`let size = len;` still leaves the input type open. Write `let size: (str) => i32 = len;` for a string or `let size: ([int]) => i32 = len;` for an integer list. To produce an `int` length, use `(s: str) => int(s.len())`.

## Rules

- Look up the bare name as a value. Keep local bindings, constants, functions and imports ahead of the prelude. A nearer name wins even if its type is incompatible. A function in a sibling file still requires a path or an import.
- A reference has no receiver. For example, when `Seat` has a `sum(self)` method, `sum(seat)` and `seat.sum()` call that method. In `seats.map(sum)` the name must resolve independently. Without a visible free `sum`, the prelude reduction requires an iterable and rejects a `Seat`. Use `seats.map(Seat::sum)` to pass the method.
- Apply [RFC 0105](0105-named-callbacks.md) to the expected signature. Require a complete list of parameter types, including the empty list for a nullary function. A full annotation, a unique function member in a union, a consumer or a later argument can supply the context. Keep the usual inference limits. Never search input types to find a combination that compiles.
- Check the selected prelude operation with one ordinary parameter per input, in order. Accept precisely the arities and operand types supported by that operation. Use any expected result to check the operation, including the element type for `let empty: () => [int] = list;`. Require the result to match exactly. Otherwise infer it. A reference cannot turn an `i32` result into an `int` or inject it into a union. The function value itself can be a union member.
- Use the ordinary closure convention on Wasm and CPython. Reading the reference selects a function. It does no parsing, printing, iteration or allocation of a collection result. A call evaluates its arguments once and supplies their values to the operation. Traversals crossing a function boundary become ordinary values. An operation such as `range` can still return its compact range value.
- Keep diagnostics on the name for a missing signature or invalid operation. Preserve import suggestions when a declaration with that spelling is outside the current scope.

## Alternatives and costs

Lambdas already express conversions and can select a method or reorder arguments. A prelude reference saves that wrapper for the common case. Giving each name a default type would make `len` arbitrarily favor one kind of collection. Looking for methods according to a consumer's input type would let a new method redirect an existing reference such as `items.map(str)`. Each distinct operation and signature can add a private function to the output. Repeated references can share its body.

## Compatibility

Direct calls, qualified paths and explicitly bound methods keep their rules. Previously rejected references can now compile or receive a more specific diagnostic. No grammar, public export or host lookup changes are required. [RFC 0112](0112-qualified-callbacks.md) extends these rules to type-qualified built-ins such as `int::from_bytes` and explicit collection constructors such as `list::<int>`.

## Verification

Run the guide and a program that processes multiple lines of text on both targets. Compare references with typed lambdas at valid and invalid signatures. Include generic consumers in both argument orders, default parameters, aliases, overloads, data in collections and unions, scoped imports, method collisions, missing context, side effects on invocation and garbage collection. Check bounded inference, shared bodies and stable artifacts under file and declaration reordering.

## Open questions

[RFC 0112](0112-qualified-callbacks.md) resolves the question of references to type-qualified built-ins and explicit type arguments.

## Decision and evidence

Use complete input types and resolve the name before checking the body. A [private function](../src/check/calls/prelude.rs) can use the existing prelude checker for all operations, including variable arities and traversals. This keeps the lexical choice independent of methods on the parameter types. The [result preview](../src/check/related/callbacks.rs) can supply an earlier `Option::None` with the result type of a later callback. A comparison with typed lambdas across 136 operations exposed missing evidence for cases such as `repr` on aggregates and `decode` on views. Both the preview and ordinary checks now agree on the tested signatures.

The [execution cases](../tests/conformance/prelude_callbacks.rs) run the guide and exercise data conversions, effects, branches and generic calls. The [transcript](../examples/transcript.goo) gives `strip`, `bool`, `split`, `len` and `max` their signatures through collection operations. [Specialization tests](../tests/specialization.rs) cover errors, size limits and sharing. [Module tests](../tests/cli/modules.rs) and [order tests](../tests/order.rs) check lexical scope and reproducible builds. The [callback fixture](../tests/fixtures/callbacks.goo) retains 12,000 prelude references through garbage collection on both targets.
