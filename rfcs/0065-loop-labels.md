# RFC 0065 · Loop labels

**Status** Implemented
**Opened** 2026-12-17
**Related work** [Loop expressions](0064-loop-expressions.md), [conditional bindings](0017-conditional-bindings.md), [comprehensions](0023-comprehensions.md)

## Problem

A search through rows may skip the rest of one row or finish the entire search partway through that row. Unqualified `break` and `continue` only affect the innermost loop. Propagating a separate flag through each level duplicates the stopping condition.

## Guide

```rust
fn main() {
  let lines = ["item # apple", "red apple pear"];
  println(find(lines, "apple"));
  println(find(lines, "plum"));
}

fn find(lines: [str], word: str) -> Option<(i32, i32)> {
  let mut next = 0;
  'lines: loop {
    let row = next;
    let Option::Some(line) = lines.get(row) else { break Option::None; };
    next += 1;
    for (column, token) in line.split().enumerate() {
      if token == "#" { continue 'lines; }
      if token == word { break 'lines Option::Some((row, column)); }
    }
  }
}
```

```text
Option::Some((1, 1))
Option::None
```

Here `#` starts a comment. A match ends the search immediately. A comment skips any further tokens on the same line.

## Rules

- Place an apostrophe and an identifier followed by a colon before `loop`, `while`, `while let` or `for`. Use the ordinary identifier rules and reject `'_`. The apostrophe touches the identifier. A labeled `loop` always starts a loop expression, even if the package has a struct called `loop`.
- A label is visible in the loop body, including nested loops. A `while` condition runs in its loop and can use its label. The source and bounds of a `for` run before that loop begins. Inside those expressions the outer labels remain visible. Labels are local to the current function or lambda. Parameter defaults have their own scopes.
- Look up the innermost enclosing loop with the given name. As with locals, an inner label can temporarily hide an outer one. Labels have their own namespace. A value, type, method or package declaration with the same name has no effect.
- `break 'name;` leaves that loop. `continue 'name;` starts its next iteration. Each intervening loop is left immediately. The target keeps its normal step, condition checks and fresh bindings. Ordinary `break;` and `continue;` still address the innermost loop.
- `break 'name expr;` evaluates the expression once and gives it to the named `loop`. The target supplies the type context. Its labeled and unlabeled exits agree on one result type. A nested loop with only exits to its parent has no result of its own. Count the break at its destination for reachability and inference.
- Reject a missing target, a label on another construct, a break value sent to `for` or `while`, or a value after `continue`. For example, `'scan: for x in xs { loop { break 'scan x; } }` is invalid because `'scan` names a `for`.

## Alternatives and costs

[The Rust Reference](https://doc.rust-lang.org/reference/expressions/loop-expr.html#loop-labels) uses a leading apostrophe to distinguish labels from ordinary names. With a bare identifier, `break answer;` already returns a local. A numeric depth would depend on how many loops surround the statement. This spelling keeps the target explicit when someone later adds a loop. This RFC leaves labeled blocks for separate consideration.

## Compatibility

Existing programs keep their current parsing, runtime data layouts and local loop branches. The compiler resolves names before emission. A branch to an outer loop records the number of intervening loops. Wasm counts the extra structured blocks between the branch and the target. CPython jumps to the corresponding loop header or exit. Labels add no runtime objects or ownership rules.

## Verification

Exercise nesting through conditions, pattern guards, comprehensions and loop expressions. Check shadowing, Unicode, label scope, control inside break values, diagnostics, inference with later exits, closures and managed values. Compare renamed labels and equivalent unlabeled statements in every output format. Execute the guide, examples and package permutations on both targets.

## Decision and evidence

Use lexical labels on all three loop forms. Keep names out of the [intermediate code](../src/ir.rs). The [checker](../src/check/loops.rs) routes an exit to its destination's result register. [Related values](../src/check/related/loops.rs) follow the same rules for label visibility and shadowing.

The [execution tests](../tests/conformance/loop_labels.rs) include the guide, nested patterns, defaults, jumps during operand evaluation, comprehensions and 56 nested loops. [Ordering tests](../tests/order.rs) compare all output formats after a label rename and after adding a redundant local label. The [host fixture](../tests/fixtures/loop_expressions.goo) preserves captures from an inner loop through collection. The [seating example](../examples/seats.goo) uses both kinds of named exits to find adjacent seats.
