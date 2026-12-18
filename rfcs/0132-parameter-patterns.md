# RFC 0132 · Patterns in function parameters

**Status** Implemented, extended by [0138](0138-exhaustive-bindings.md)
**Opened** 2026-12-18
**Related work** [Destructuring](0015-destructuring.md), [Named arguments](0043-named-arguments.md), [Defaults](0044-default-parameters.md), [Lambda patterns](0050-lambda-patterns.md), [Whole values](0072-at-bindings.md), [Tuple rest patterns](0121-tuple-rest-patterns.md)

## Problem

A callback such as `((x, y)) => x + y` names the two coordinates where it receives them. Moving the callback to a declared function currently requires naming the pair and unpacking it again in the body. An initializer for a later parameter cannot use those local names.

## Guide

```rust
type Point = (i32, i32);

fn move_by((x, y): Point, (dx, dy): Point) -> Point {
  (x + dx, y + dy)
}

fn main() {
  let origin = (2, 3);
  println(move_by(origin, (4, 5)));
  println(origin.move_by((1, 0)));
}
```

```text
(6, 8)
(3, 3)
```

Each pair fills one argument. The first pair can also arrive through a dot call.

Give the whole input a name to accept a named argument. The default below can read both coordinates.

```rust
type Point = (i32, i32);

fn offset(p @ (x, y): Point, by: i32 = x + y) -> Point {
  assert(p == (x, y));
  (x + by, y + by)
}

fn main() {
  println(offset(p: (1, 2)));
  println(offset(by: 2, p: (3, 4)));
  println((3, 5).offset(by: 1));
}
```

The three lines are `(4, 5)`, `(5, 6)` and `(4, 6)`. Writing `offset(x: 1, y: 2)` is a mistake. The function takes one point and an optional distance. Write `offset(p: (1, 2))` or `offset((1, 2))`.

## Rules

1. A declared function parameter has the form `pattern: Type` followed by an optional `= expression`. The annotation describes the whole input. The existing bare `self` receiver retains its special first position and inferred type. These rules also apply to generic declarations, overloads, associated functions and parameters after a receiver.
2. Use the same unconditional patterns as lambda parameters. Names, `_`, tuples including `()` and tuple rests, structs, a list rest with no required elements and whole-value bindings can nest. Match the pattern against the declared type in the declaring file, including aliases. A literal, enum variant or list with a required element can fail. Handle it inside the body with `match` or `let ... else`. Reject patterns that demand an unavailable field or the wrong shape even in an unused declaration.
3. Each bound name is immutable and unique across the parameter list, including nested names and the receiver. A discard never introduces a name. A parameter's bindings are visible in subsequent defaults and throughout the body. Its own initializer sees the preceding scope. The existing rules for shadowing, captures and file imports apply.
4. A single name or the outer name of `name @ pattern` supplies a label. All other parameters, including `_`, take positional arguments only. Names inside a pattern never become labels. The usual rule that required inputs precede defaults still applies. A later label can skip an optional positional input. It cannot skip a required one.
5. The full input types determine arity, inference and overload identity. Two declarations cannot differ only in their patterns. A positional spread expands the supplied tuple into arguments before matching them to the signature. For a function taking a single pair, use `f(pair)`. Writing `f(...pair)` supplies two arguments. A saved function takes the original whole inputs with no labels or omissions.
6. Evaluate supplied expressions once in written order. Fill gaps in parameter order. A default that uses several names from an earlier input gets one copy of its argument slot and projects those names from the value. It never evaluates the caller's expression again. Function bodies unpack the same values. Both targets keep the existing calling convention and garbage collector.

## Alternatives and costs

Keeping explicit `let` bindings inside the body works well when the binding is needed only on one path. It leaves defaults unable to use those bindings. Giving every component its own label would force a caller to know how the callee unpacks a value and would make a field rename an interface change. A separate label syntax would duplicate the existing `@` form.

A long pattern can make a public signature hard to read. A plain parameter followed by a local binding remains available. A default and the body can each need projections from the same input, including a tuple for a named rest.

## Compatibility

Existing Goo calls keep their labels and input types. Repeated discarded parameters become legal. When changing `p: Point` to `(x, y): Point` in an exported declaration, keep `p @` to preserve calls with `p:`. The Python and Wasm interfaces continue to take all argument values in their original positions.

Rust users of the compiler see `(Pattern, Type)` pairs in `syntax::ItemKind::Function.params`. A resolved `Signature` has a `patterns` entry for each input. Each entry of `bindings` contains the input index and one bound identifier. Discards have no entry.

## Verification

Compare equivalent declarations using explicit `let` bindings. Test named calls, spreads, omitted parameters with effects, generic records, callback captures, saved methods, overloads, repeated discards and errors at nested spans. Reorder files and declarations, check dependency visibility and verify both emitters with deep and wide patterns, host arguments and collection after a callback escapes.

## Open questions

Should a method ever unpack the implicit receiver in its signature? The receiver remains `self` here. A method can already write `let Reading { value, .. } = self;` for a struct.

## Decision and evidence

In a 115,274-program comparison the prototype preserved all 36,613 previous successes. For 4,388 newly accepted programs the Wasm binary and all three Python bytecode files matched those from explicit bindings at the start of the body and any initializer that read the input. Testing a version that unpacked values after a print showed why the comparison needs to preserve operation order.

Keep one input per pattern, with a label only on a whole-value name. The [label sheet example](../examples/sheets.goo) uses two fields to set a later default. The [execution tests](../tests/conformance/fn_patterns.rs) exercise saved methods, callbacks, tail calls and wide inputs. The [package tests](../tests/cli/modules.rs) check label visibility and the [order tests](../tests/order.rs) compare binaries with explicit bindings across files. The [host fixture](../tests/fixtures/fn_patterns.goo) exercises discarded positions and captured input fields.
