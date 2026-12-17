# RFC 0057 · Receiver methods

**Status** Implemented, call priority superseded by [0083](0083-uniform-calls.md)
**Opened** 2026-12-17
**Related work** [Package compilation](0001-package-compilation.md), [managed values](0008-managed-values.md), [named arguments](0043-named-arguments.md), [defaults](0044-default-parameters.md), [record updates](0047-record-updates.md), [associated functions](0056-associated-functions.md)

## Problem

A reader who knows `p` is a point can understand `p.squared()` without repeating the type name in `Point::squared(p)`. Package functions can use dot syntax, but unrelated types often want the same operation with different arguments. We want a type to declare which of its functions can be called on a value and let the compiler choose that function from the value’s static type.

## Guide

```rust
fn main() {
  let start = Point::new(3, 4);
  let end = start.shift(dy: 5);
  println(start.x, start.y, end.x, end.y);
  println(end.squared(), Point::squared(start));
  let pending = State::Live(end);
  println(pending.label(), State::Missing.label());
}

impl Point {
  fn new(x: i32, y: i32) -> Self { Self { x, y } }

  fn shift(self, dx: i32 = 0, dy: i32 = 0) -> Self {
    Self { x: self.x + dx, y: self.y + dy }
  }

  fn squared(self) -> i32 { self.x * self.x + self.y * self.y }
}

impl State {
  fn label(self) -> str {
    match self {
      Self::Live(point) => f"({point.x}, {point.y})",
      Self::Missing => "missing",
    }
  }
}

enum State { Missing, Live(Point) }
struct Point { x: i32, y: i32 }
```

```text
3 4 3 9
90 25
(3, 9) missing
```

The first parameter `self` is the point or state at the left of the dot. In `start.shift(dy: 5)` the call passes `start`, fills `dy` and evaluates the default for `dx`. Both points remain available. Calling a method uses the same GC-managed values as calling a package function. Use `Self` in a type or constructor and `self` for the current value.

## Rules

- In a function declared inside `impl`, a bare `self` in the first position declares a receiver. Its type is `Self` including every parameter of the block. It is required. Reject `fn f(n: i32, self)` and `fn f(self = value)`. Ordinary parameters with names and explicit types keep their previous meaning, including a parameter named `self`.
- The receiver follows ordinary parameter rules. No special reference, ownership, mutability or lifetime syntax is needed. A record update can return a new value. Closures may capture `self` under the existing capture rules.
- `value.f(args)` supplies `value` at position zero of the selected method. Evaluate that expression exactly once, before every written argument. Evaluate the remaining arguments in source order and defaults in declaration order. A default may use `self`. A second `self: value` argument in a dot call is an error.
- Apply [RFC 0083](0083-uniform-calls.md) to `f(value, args)` and `value.f(args)`. First consider a method on the receiver’s type, then a lexical binding or visible function. A dot call can select a function-valued field before a built-in. Once a name selects a function group, a visibility error, wrong arity or type mismatch is an error for that group. A function declared without a receiver is available through the type only. A field access without a call continues to read a field.
- Look up a method on the underlying struct or enum, including through type aliases. A private method is accessible throughout the defining package. A `pub fn` method is reachable in other packages through values of its type. Neither receives an independent host export. A method cannot share a name with an enum variant. All overloads of a name must agree on whether there is a receiver.
- Use the type of the receiver to bind the block parameters. Infer the function’s type arguments as for a direct call or give them after the method name. For `impl<T> Boxed<T>` with `fn map<U>(self, f: (T) => U) -> Boxed<U>` the call `b.map::<str>(x => str(x))` supplies only `U`. If the receiver itself needs context, annotate it or supply its type arguments first.
- Qualified calls and unbound function values use the ordinary associated function rules. `Point::shift(p, dx: 2)` passes `p` as the first argument. `let measure = Point::squared;` gives a function taking one `Point`. Qualified syntax also works when a package function has the same name.

## Alternatives and costs

Implicitly making every first parameter of type `Self` a receiver would silently extend the set of dot calls when a helper happens to take that type. A bare `self` records the intention at the declaration. The original proposal put package functions first. That allowed imports to change the meaning of a method call. [RFC 0083](0083-uniform-calls.md) gives methods priority and allows a module path to select a free function.

## Compatibility

[RFC 0104](0104-public-overloads.md) allows public method overloads, including declarations split across implementations of the same type. All candidates agree on visibility and receiver mode.

There are no new global keywords. Existing declarations use explicit types for every parameter. A method lowers to the same calls, tail calls and function values as the corresponding qualified function. The two targets share dispatch and argument evaluation. Record layout, garbage collection and the host calling convention stay the same.

## Verification

Execute the guide. Cover the evaluation order of receivers, named arguments and defaults. Check generic aliases, unions, byte literals, enum patterns, recursion, callbacks, methods with built-in and package names, callable fields, erroneous signatures, duplicate names, imports and private methods. Compare qualified and dot calls across declaration orders and both backends. Keep a captured receiver alive through host collection.

## Decision and evidence

A bare `self` requests a receiver, and the [parser](../src/parser.rs) supplies its type from the current implementation. [Method selection](../src/check/calls/targets.rs) uses the nominal type and its arguments. The [argument checker](../src/check/calls/direct.rs) keeps the receiver’s register, excludes it from dot-call argument counts in diagnostics and reuses the ordinary overload and default rules. A generic chain can supply type information to an earlier expression without evaluating the receiver during inference.

The [method suite](../tests/conformance/methods.rs) exercises the guide, names shared with built-ins and fields, named arguments, defaults, `?`, capture and tail recursion. [Package tests](../tests/packages.rs) check visibility. The [artifact comparisons](../tests/order.rs) exercise split implementations, relocated dependencies and identical code for dot and qualified calls. The [host fixture](../tests/fixtures/associated.goo) returns a closure that uses `self` after a collection in [Wasm](../tests/wasm.rs) and [CPython](../tests/python.rs). The [invoice model](../examples/invoice/packages/model/src/line.goo) supplies a public method to another package.
