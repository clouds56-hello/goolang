# RFC 0064 · Loop expressions and break values

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Core expressions](0002-language-core.md), [early exits](0026-let-else.md), [related literals](0029-related-literals.md), [callback context](0046-callback-context.md)

## Problem

A loop often searches until it can return a result. The stopping condition might depend on a value computed halfway through an iteration. A separate mutable result binding requires an initial value, even when every exit can supply the real answer.

## Guide

```rust
fn main() {
  let mut n = 1;
  let (power, exponent) = loop {
    let value = 2 ** n;
    if value >= 100 { break (value, n); }
    n += 1;
  };
  println(power, exponent);
  println(first_number(["", "tea", "42", "7"]));
  println(first_number([]));
}

fn first_number(fields: [str]) -> Option<int> {
  let mut i = 0;
  loop {
    let Option::Some(word) = fields.get(i) else { break Option::None; };
    i += 1;
    if !word.isdecimal() { continue; }
    break Option::Some(int(word));
  }
}
```

```text
128 7
Option::Some(42)
Option::None
```

The loop body repeats until it leaves by `break`, `return` or another exit such as `!`. An expression at the end of the body must produce unit or leave control flow. Write `break 3;` to give the loop a value. A body ending in `3` is a type error.

## Rules

- `loop { ... }` is a block expression. It can be a function's final expression, an initializer, a value in a larger expression or a standalone statement. Use the ordinary rules for semicolons after a compound expression.
- Start each iteration in a fresh lexical scope. Reaching the end of the body starts another iteration. `continue` restarts the nearest loop immediately. An outer mutable binding keeps its updates. Closures capture values at creation.
- `break expr;` evaluates `expr` once, stores the result and leaves the nearest loop. `break;` supplies unit. As for `return`, the last semicolon immediately before `}` is optional. `break` and `continue` are statements. A branch that needs either can use a block.
- Only `loop` accepts a break value. Reject `while ok { break 1; }` and `for i in xs { break i; }`. A nested loop has its own exit. Loop control cannot cross a function or lambda boundary. A `return` still leaves its function or lambda.
- Use the expected type of the loop for its break values, including union injection, contextual byte literals and callback types. Otherwise infer the result from the first value-producing break. As for branches, a later compatible data literal may supply missing type information to an earlier one. A type annotation always gives explicit context.
- Check all break values against the same result type. An exit whose operand itself leaves control flow contributes no value. A loop with no value-producing break cannot reach its continuation, even if the body contains breaks inside a nested loop. The ordinary unreachable-code checks apply. A condition need not be evaluated at compile time to determine whether a break counts.
- Keep `loop` as a contextual word. Recognize it before `{` in ordinary expression positions. Conditions, match subjects and other positions that restrict braced literals can use parentheses, as in `if (loop { break ready; }) { ... }`. Names such as `loop()`, `item.loop` and a local in `if loop { ... }` retain their existing meanings.

## Alternatives and costs

The [Rust loop expression](https://doc.rust-lang.org/reference/expressions/loop-expr.html#infinite-loops) gives a direct spelling for the result. A value in a `while` or `for` would need an additional rule for natural completion. Keep those constructs unchanged. This proposal leaves named exits for separate consideration. An ordinary result slot and the existing loop branches suffice on both targets.

## Compatibility

Keep unambiguous record fields and updates such as `loop { n: 3 }` and `loop { ..old }`. The two ambiguous forms are `loop {}` and `loop { n }`. When a visible type named `loop` resolves to a struct, those forms remain record constructors. Otherwise they denote loops. Consult the resolved package scope, so declaration order cannot change the choice. Use `loop { continue; }` to write an unconditional loop in either scope. The host interface and garbage collection stay unchanged.

## Verification

Run the guide and test nested statements and expressions, match arms, conditional bindings, callbacks and default arguments. Check lossless value transfer, signs, left-to-right effects, shared data, many iterations, out-of-scope exits, result type mismatches and unreachable statements. Compare both targets, shuffled declarations and clean artifacts.

## Decision and evidence

Use the existing structured branches and a typed result register for each `loop`. The [checker](../src/check/loops.rs) tracks which loops accept results. [Type inference](../src/check/related/loops.rs) follows local bindings along ordinary block, conditional and match paths. It shares the lookahead budget used by other literals. Annotate the result if these paths supply too little information.

The [execution tests](../tests/conformance/loop_expressions.rs) check the guide, early exits inside break operands, contextual literals, default arguments, captures, comparison order and existing names. [Diagnostics](../tests/check.rs) cover type and scope errors, unreachable code and deep input. The [host fixture](../tests/fixtures/loop_expressions.goo) returns a tuple containing a closure, text and bytes across collections. The [search example](../examples/locate.goo) checks a sorted list and every gap between its elements.
