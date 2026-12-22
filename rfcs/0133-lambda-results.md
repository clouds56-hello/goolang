# RFC 0133 · Declared lambda results

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Functions as values](0002-language-core.md), [Generic data and errors](0004-generic-data.md), [Callback context](0046-callback-context.md), [Lambda patterns](0050-lambda-patterns.md), [Function parameter patterns](0132-parameter-patterns.md)

## Problem

A closure that captures a threshold sometimes needs an early exit. The compiler needs the result type to check `return` and `!`. Today a caller can supply that type with a whole function annotation. In a call such as `xs.map(...)` the input may already be known. It should be possible to state just the missing result type next to the body.

## Guide

```rust
fn main() {
  let minimum = 10;
  let excess = (reading: Option<i32>) -> Option<i32> {
    let value = reading!;
    if value < minimum { return Option::None; }
    Option::Some(value - minimum)
  };
  println(excess(Option::Some(14)));
  println(excess(Option::Some(7)));
  println(excess(Option::None));
}
```

```text
4
None
None
```

The first reading is four units over the minimum. An early `return` handles the small reading. For a missing reading, `!` returns `Option::None` from `excess`. All three calls finish before `main` exits.

The input can still come from a caller. For example, `[-2, 4].map((n) -> i32 { if n < 0 { return 0; } 2 * n })` yields `[0, 8]`. The list supplies the type of `n`.

Writing `(x: i32) -> str { x }` is a type error. Use `(x: i32) -> str { str(x) }` to convert the value. When the result is clear and no early exit needs a type, `(x: i32) => str(x)` is shorter.

## Rules

- Add `(parameters) -> Type { statements ... tail }` as a lambda expression. Require parentheses for every arity and a block after the complete type. An existing `x => expression` or `(parameters) => expression` keeps its grammar and contextual inference.
- Parse a result type with the ordinary type grammar. A tuple, union or function is one result. In `(x: i32) -> (i32) => i32 { y => x + y }` the function type ends at the opening brace. A parenthesized expression followed by `=>` in a match guard still ends at the arm delimiter.
- Check input patterns and annotations as for an arrow lambda. The enclosing call or binding may supply some or all inputs. A result alone supplies no input types. Lambdas have no special `self` parameter or default parameters. Calling a function value uses positional arguments.
- Resolve the annotation in its lexical scope. It may refer to an alias, an enclosing type parameter or `Self` inside an implementation. If a context already requires a result, it must agree with the declared result just as an input annotation must agree with its context.
- Check the block like a declared function body. Each ordinary tail and `return` must provide the declared type. An empty body or a path with no value yields `()`. For a dictionary result, write `{ {} }` or `{ dict() }` to return an empty dictionary. If a following expression could continue the preceding one, separate them with a semicolon, as in `if n < 0 { return []; }; [n]`.
- Propagation through `!` exits the nearest function or lambda. A declared or contextual nullable result propagates absence. A `Result` propagates compatible errors. An arrow lambda using `!` with no known result infers `Result` under [RFC 0299](0299-failure-propagation.md). A lambda cannot break or continue a loop outside it.
- An annotation supplies the callback result during type inference and receiver selection, including when the body has no tail. It does not make an invalid body valid or make additional functions visible. Visible methods and lexical names follow [uniform calls](0083-uniform-calls.md).
- Construction captures the current values used by the block. Calls evaluate the block on demand. Input slots, closure representation and garbage collection are unchanged on both targets.

## Alternatives and costs

A binding such as `let f: (i32) => i32 = x => { ... };` already works. It moves the result away from the expression and can require repeating known inputs for an inline callback. Inferring from the first `return` would give source order an influence on integer widths and could leave the success type of a propagated error undetermined. A block after `-> Type` makes the end of a function-valued result clear and matches the existing declared function syntax. It adds a second form to learn.

## Compatibility

No new keywords or operators are required. Existing Goo source, host calls and binary formats keep their meaning. In the Rust syntax tree, the second field of `ExprKind::Lambda` now holds `Box<LambdaBody>`. Match `LambdaBody::Expression` for the existing expression form or `LambdaBody::Block { result, body }` for the new form.

## Verification

Compare both forms with the same full signature and body. Check standalone and contextual inputs, nested functions, aliases, imports, generic methods, early returns, failure propagation, literal widths and mismatches. Run large captured inputs, wide callbacks and collection checks on each host. Verify declaration order, type limits and stack bounds.

## Open questions

Should inference combine explicit returns in an unannotated arrow lambda without propagation? [RFC 0299](0299-failure-propagation.md) covers lambdas that use postfix `!`.

## Decision and evidence

Of 20,160 paired declarations, 15,900 produced the same four binaries and 4,260 failed in both forms. The prototype preserved all 56,901 earlier successes across 155,594 inputs. The block marker also allows an immediately invoked typed lambda in a condition without changing how the parser finds a match arm.

The [greenhouse example](../examples/greenhouse.goo) uses a local result with propagation and a second lambda with contextual input. The [execution tests](../tests/conformance/lambda_results.rs) check nested blocks, captures, result hints and method priority. The [order tests](../tests/order.rs) compare emitted files for the two forms. The [host fixture](../tests/fixtures/lambda_results.goo) exercises early returns after collection.
