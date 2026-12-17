# RFC 0058 · Bound method values

**Status** Implemented, pipe syntax superseded by [0083](0083_uniform_calls.md), function references extended by [0105](0105_named_callbacks.md)
**Opened** 2026-12-17
**Related work** [Managed values](0008_managed_values.md), [explicit type arguments](0019_explicit_type_arguments.md), [default parameters](0044_default_parameters.md), [associated functions](0056_associated_functions.md), [receiver methods](0057_receiver_methods.md)

## Problem

Passing a receiver method to a higher-order function currently needs an extra lambda. In `items.map(n => load_scale().apply(n))` the call to `load_scale` runs for every item. A separate binding can hold the scale before the lambda is created. A bound method should express the same one-time evaluation directly.

## Guide

```rust
fn main() {
  let mut scale = Scale { factor: 3 };
  let triple = scale.apply;
  scale = Scale { factor: 10 };
  println([2, 4, 6].map(triple));
  println(triple(7), scale.apply(7));
  let repeat = scale.repeat::<str>;
  println(repeat("ok").len());
}

impl Scale {
  fn apply(self, n: i32) -> i32 { self.factor * n }
  fn repeat<T>(self, value: T) -> [T] { [value] * self.factor }
}

struct Scale { factor: i32 }
```

```text
[6, 12, 18]
21 70
10
```

The stored `triple` uses the scale in effect when the method was selected. Reassigning `scale` leaves the earlier callback available. Its type is `(i32) => i32`. The unbound `Scale::apply` still has type `(Scale, i32) => i32`.

## Rules

- In a value expression, `receiver.name` first reads an existing field. If there is no field, select a visible receiver method on the underlying struct or enum. Look up the method using the receiver’s static type, including when an alias or import supplies that type. Package functions, built-ins and associated functions without a receiver keep their existing rules. A method can be private to the defining package.
- Evaluate the receiver exactly once when creating the function value. Preserve that value through assignments, loop iterations, further closure captures and garbage collection. A later call uses the saved value as the first argument. The resulting function accepts the remaining parameters in declaration order, including any with defaults. As with other function values, supply those arguments positionally.
- A method value needs a single specialized signature. The receiver supplies its own type arguments. For a method with type parameters, use `value.name::<T>` to supply them. This spelling explicitly selects a method. Reject `let repeat = scale.repeat;` in the example because the method’s own parameter `T` is missing. Multiple matching overloads require a direct call.
- `receiver.name(args)` remains a direct dot call under [RFC 0057](0057_receiver_methods.md). The distinction matters for names shared with fields and package functions. For instance, if an object has a field `run` and a method `run`, `let action = obj.run;` reads the field. Both `obj.run()` and `run(obj)` call the method. `Type::run` always selects the unbound method.
- Use `scale.apply(n)` or `Scale::apply(scale, n)`. To use a saved method, write `let f = scale.apply;` and then `n.f()` or `f(n)`. See [RFC 0083](0083_uniform_calls.md) for evaluation order.

## Alternatives and costs

An explicit closure can adapt arguments, use names, omit defaulted parameters and choose between overloads. Keep that option. A bound method covers the common case of capturing a single receiver. Giving existing fields priority for plain access preserves every field read. Giving a specialization priority over a field allows a generic method to be selected unambiguously.

## Compatibility

The change makes additional value expressions legal. It preserves all direct calls and the representation of function values. Both backends can store the receiver in an ordinary closure environment and share a private forwarding function per method. A direct call requires no additional allocation.

## Verification

Execute the guide. Check generic, overloaded, imported and private methods, collisions, fields, defaults, evaluation order, receivers captured from loops, nested callbacks and dot calls. Check inferred callback types and typed literals. Verify forwarding function sharing and pruning, unchanged direct calls, declaration order and host retention through collection on both targets.

## Decision and evidence

The [checker](../src/check/data.rs) looks for a field first on plain access and resolves a method when appropriate. A bound method captures the evaluated receiver in an ordinary closure. All specializations use the same [private forwarding function](../src/check/generated.rs). The [stamp example](../examples/stamps.goo) uses successive versions of a receiver to apply two different labels to the same inputs.

The [conformance tests](../tests/conformance/bound_methods.rs) check evaluation order, nested captures, callbacks and name collisions. [Frontend tests](../tests/check.rs) check invalid references and sharing. [Package tests](../tests/packages.rs) cover private access, and [order tests](../tests/order.rs) use stored methods across files and dependency packages. The [host fixture](../tests/fixtures/callbacks.goo) retains 12,000 distinct enum receivers with nested lists through collection on [CPython](../tests/python.rs) and [Wasm](../tests/wasm.rs). [Wide calls](../tests/conformance.rs) check 999, 1,000 and 1,050 explicit arguments.
