# RFC 0136 · Inferring lambda inputs from contextual callbacks

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Uniform calls](0083-uniform-calls.md), [Argument context](0099-argument-context.md), [Named callbacks](0105-named-callbacks.md), [Lambda results](0133-lambda-results.md), [Contextual parameters](0134-contextual-callbacks.md), [Inferring callback results](0135-callback-result-inference.md)

## Problem

A generic function can take a source, an operation on its elements and an optional `iter` callback. If `source.iter()` returns `[Sample]`, a caller can already omit `iter`. The element operation still needs an annotation such as `(s: Sample) => s.reading()`. Repeating the element type makes code harder to change, especially when the source type comes from a different package.

## Guide

```rust
fn convert<T, U, R>(value: T, render: (U) => R, using parse: (T) => U) -> R {
  render(parse(value))
}

fn parse(text: str) -> i32 { text.len() }

fn main() {
  println(convert("tea", n => n * 2));
  println("lime".convert(n => n + 1));
  println(convert(render: n => [n], value: "pear"));
}
```

```text
6
5
[4]
```

The text argument establishes `T = str`. The visible `parse` function accepts a string and returns an `i32`, so the compiler can use `i32` for `U` before checking `render`. The first two lambdas produce integers and the last produces a list. Argument labels can put the lambda before the source.

Moving `parse` to `words.goo` leaves these calls without a visible parser. Import it with `use words::parse;` or pass it at the call with `parse: words::parse`. A lambda annotation alone cannot bring a function into scope.

## Rules

- Use the existing direct-call rule. Only one parameter layout may remain after matching type arguments, arity and labels. The result context, supplied arguments and explicit annotations keep their usual priority. Ordinary expression defaults supply no types.
- When the declared type of a written callback still has a missing input, inspect the arguments and omitted `using` parameters without evaluating them. A later value, a typed parameter of the same lambda or a fixed function reference can provide a starting type.
- Apply [RFC 0135](0135-callback-result-inference.md) to each omitted callback with known inputs. A receiver method still wins over a local or imported free function. A written callback that was waiting on an input may supply another result once that input becomes known. For example, a parser can determine the input of a projection, whose result determines the input of a formatter.
- Use the evidence to fill missing positions in the current callback's inputs. Check its body, result and all remaining arguments normally. Keep unrelated type choices, including the widths of numeric literals, local to their own expressions.
- Follow the existing callback rules for named references, destructuring, lambdas in control flow and explicit return types. A cycle without a known starting type still requires an annotation or an explicit argument. When a missing input points to an operation whose inputs are known, report a lookup or signature error at the call if possible.
- Evaluate each written argument once in source order, then supply omitted arguments in declaration order. Closures capture the same values as in the explicitly annotated call. Preserve the existing inference and type-size limits.

## Alternatives and costs

Requiring an annotation keeps the compiler simpler. It also requires callers to spell a type they can already obtain from the declared parser or iterator. Reordering argument evaluation would change observable side effects. The proposed type preview adds work to generic calls that need it. It has a separate budget so that looking for a callback cannot exhaust the budget for neighboring literals.

## Compatibility

The syntax and host interfaces stay the same. New calls should agree with explicitly annotated versions on CPython and WebAssembly. As with RFC 0135, a newly known receiver can select its method before a free function. Qualify a free function to request it directly. A missing parser can now give a more specific diagnostic than a missing lambda input.

## Verification

Compare generated programs with and without annotations. Exercise reversed arguments, dependencies, scoped names, receiver priority, overloads, nested callbacks, early returns, cycles and size limits. Check that the binaries survive package reordering and that returned closures remain callable after collection.

## Open questions

Should this extend to multiple possible layouts if their callback parameters agree? This proposal keeps the single-layout rule.

## Decision and evidence

The initial prototype matched 24,576 explicitly typed controls across all four binary formats. Tests with later function references and partly annotated lambdas exposed additional sources of evidence. The revised prototype uses those types and checks written and omitted callbacks in dependency order.

Adopt this rule. A second comparison found that a block returning a typed local can already constrain an overloaded operation. Inspect a returned function's own type first. If the preview cannot tell whether it needs an input type, leave it to ordinary checking. Wide lambda tests also exposed repeated previews of the same expression. Reading the function shape once allowed 4,000 inputs to fit within the existing budget.

See the [execution tests](../tests/conformance/context_inputs.rs), [package checks](../tests/cli/modules.rs), [host fixture](../tests/fixtures/context_inputs.goo) and [readings example](../examples/readings.goo).
