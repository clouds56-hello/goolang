# RFC 0125 · Tuple arguments

**Status** Implemented
**Opened** 2026-12-18
**Related work** [Named arguments](0043-named-arguments.md), [Defaults](0044-default-parameters.md), [Uniform calls](0083-uniform-calls.md), [Argument context](0099-argument-context.md), [Tuple rest patterns](0121-tuple-rest-patterns.md)

## Problem

A map stores coordinates in pairs. A distance function takes four numbers. Passing two stored points currently requires four field selections or two destructuring bindings. Repeating a call such as `next_point()` for each coordinate can even read two different points.

## Guide

```rust
fn blocks(x0: i32, y0: i32, x1: i32, y1: i32, scale: int = 1) -> int {
  (abs(x1 - x0) + abs(y1 - y0)) * scale
}

fn main() {
  let start = (1, 2);
  let finish = (4, 6);
  println(blocks(...start, ...finish));
  println(blocks(...start, 4, 6, scale: 2));
}
```

```text
7
14
```

The first call supplies `1, 2, 4, 6` and uses the default scale. The second mixes a pair, ordinary arguments and a named argument. Writing `blocks(start, finish)` still passes two values. Put `...` before each pair whose fields belong in separate argument positions.

A list such as `[1, 2]` has no fixed argument count. For a known pair use `(1, 2)`. For a list, first check the shape with a list pattern and pass the bound elements.

## Rules

- A positional argument may start with `...` followed by one expression. The expression runs to the usual argument delimiter. Several spreads can appear in one call. All positional arguments precede the first named argument. A label takes one value.
- Each spread supplies the top-level fields of one statically typed tuple in index order. A singleton supplies one field. Nested tuples stay intact. Unit `()`, lists, strings, ranges and unions without a narrowed tuple type have no such expansion.
- A direct tuple literal supplies its field expressions in place. Thus `f(...([], b"x"))` has the same parameter hints as `f([], b"x")`. This also applies to scalar constant calls whose fields are valid constant expressions. A computed source must have its own tuple type. A stored `bytes` field keeps that type even if a literal in the same position would receive a `bytearray` hint.
- Expand before selecting an arity, overload or parameter layout. Treat each field as a separate positional value for generic inference, union injection, duplicate arguments and defaults. A dot supplies the receiver before the expanded arguments. In `f(...args)` the first field can itself select a receiver method under [uniform calls](0083-uniform-calls.md). All ordinary rules for lexical lookup, qualified names, aliases, callable fields, constructors and prelude functions apply.
- Evaluate the callee or receiver according to the ordinary call rules. Evaluate each supplied expression once in source order. Snapshot a computed tuple before evaluating the next argument. Project its fields without copying the objects they reference. An exit skips the rest of the call. A returning guard can narrow a later argument. The first value-producing `break` still determines an unannotated loop result. Evaluate omitted defaults after supplied arguments as usual.
- Count the types of fields projected from computed spreads together against the existing 16,384-node expansion budget per call. Diagnose an excessive expansion at the spread that crosses the limit. Direct literal fields are ordinary written arguments.
- Both targets use fixed call layouts. No parameter declaration, public function signature, tuple representation or runtime argument protocol changes.

## Alternatives and costs

Explicit destructuring remains useful when fields need meaningful names or appear in more than one expression. TypeScript's `...` gives a visible marker at each expansion site. Python's `*` is another familiar option, but `*` already multiplies and repeats tuples. Two dots would reuse the pattern rest marker and make a missing range bound harder to diagnose. The parser keeps `1...5` as a range ending in `.5` and reports the existing integer-bound error.

An arbitrary iterable would require a runtime arity check or a variadic parameter. Fixed tuples keep the call statically checkable. A computed argument requires type information before overload selection and one projection per field. A read-only preview must respect lexical scope and limit its work. A loop exit can require a second check of the source once the earlier arguments have established the loop result.

## Compatibility

Existing calls keep their meaning. A tuple without `...` stays one argument. Compiling a package still preserves module boundaries and declaration-order independence. Rust consumers that match every `syntax::ExprKind` variant need a case for `Spread(Box<Expr>)`. The parser expands direct nonempty tuple literals into ordinary positional expressions.

## Verification

Run the guide, mixed calls, callbacks, defaults, guards, value-producing loops and errors on both targets. Compare literal expansion with separate arguments and saved expansion with explicit field reads. Vary file order, aliases and unrelated declarations. Exercise wide calls and keep views and closures alive across collection after releasing the original tuple.

## Open questions

Expansion inside tuple literals and variadic declarations would each need separate rules. Neither is required for calling a fixed signature.

## Decision and evidence

Adopt fixed tuple expansion. The [checker](../src/check/calls/spread.rs) can use the existing positional layouts and the [walking route](../examples/coordinates.goo) can pass adjacent points directly. The [execution tests](../tests/conformance/tuple_arguments.rs) cover effects, inference and early exits. The [host tests](../tests/fixtures/tuple_arguments.goo) exercise shared views, callbacks and mutable snapshots.

The local prototype preserved all acceptances and diagnostic messages in 32,768 comparisons for each of the two forms. An early version checked tuple sources before earlier guards and loop exits. The revised checker keeps those effects in written order.
