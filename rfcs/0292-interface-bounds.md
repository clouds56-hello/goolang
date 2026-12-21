# RFC 0292 · Interface bounds on function type parameters

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Named callbacks](0105-named-callbacks.md), [Contextual callbacks](0134-contextual-callbacks.md), [Type argument placeholders](0137-type-argument-placeholders.md), [Structural interfaces](0291-structural-interfaces.md)

## Problem

A parameter of type `Model` can hold different receivers with a
common operation. A trainer may need to return the exact type of its
input or work on a list of that type. Returning `Model` hides fields
needed by the caller. Returning an unconstrained `M` preserves them
but gives the algorithm no way to call `forward`.

## Guide

Save this as `evaluate.goo` and run `goo run evaluate.goo`.

```rust
interface Model {
  fn forward(self, x: i32) -> i32;
}

fn evaluate<M: Model>(model: M, x: i32) -> (M, i32) {
  (model, model.forward(x))
}

struct Scale { factor: i32 }

impl Scale {
  fn forward(self, x: i32) -> i32 { x * self.factor }
}

fn main() {
  let (model, y) = evaluate(Scale { factor: 3 }, 4);
  println(model.factor, y);
}
```

```text
3 12
```

The caller inferred `M = Scale` and retained the `factor` field.
Inside `evaluate`, `model.factor` is an error. The body has access to
`forward` because the bound declares that operation. Passing `3` as the
first argument is also an error. An `i32` has no `forward` method.

Choosing `fn predict(model: Model)` lets different values share one
interface. Choosing `fn train<M: Model>(model: M) -> M` ties the
result to the input. A repeated `M` in a signature refers to the same
static type at each occurrence.

## Rules

- Write `T: Contract` in the angle list of a function or method.
  Each type parameter can name one interface, including an import,
  alias or instantiation such as `Source<U>`. Resolve all parameter
  names before their bounds. Only an interface is a valid bound.
  Type declarations and `impl` headers keep their existing syntax.
- Check the body in terms of its declared parameters, independently
  of the concrete types used by callers. A bound
  adds the interface methods in receiver position, including saved
  methods and `using` callbacks. Ordinary free functions still follow
  lexical lookup. Forwarding a bounded value to another constrained
  function requires the caller's bound to supply the needed operations.
  [Inferred type requirements](0294-type-requirements.md) are separate
  from interface bounds. They check whether a type can be formed and
  may coexist with a bound on the same parameter.
- Infer the concrete receiver type by the existing call rules.
  An unambiguous method signature on a known receiver may determine
  remaining arguments of a bound. For example, `S: Source<T>` can
  determine `T` from `S.read`. Explicit arguments and known result
  context remain fixed. Every bound must be resolved at the call
  or when forming a reference, including unused operations.
- Bounds validate the selected signature. They do not distinguish
  duplicate overloads or break ties. A specialization such as
  `evaluate::<Scale>` must satisfy the same requirements as an inferred
  call. Method visibility and Python type sources belong to the point
  of specialization. Resolve each requirement using RFC 0291. Reject
  cyclic searches for a method implementation. To stop requirements
  that keep growing the receiver type, the prototype permits 32
  simultaneous nested method tables. This limit concerns resolution
  of implementations. It does not restrict ordinary calls or loops.
- The body, captured callbacks and parameter defaults receive the
  implementations of the required methods. Keep the original
  parameter and result representations. Pass one set of operations
  per constrained type parameter, shared by all its occurrences.
  The operations take an explicit receiver internally. The language
  introduces no extra positional or named argument.
- An imported Python class retains its class type through a bound.
  A dynamic receiver retains `PyObject`. The implementation checks
  known signatures statically and Python results on use. A bound on
  a dynamic receiver cannot promise a particular Python class or
  that two dynamic inputs have identical runtime classes.
- A public bounded function is callable from Goo. Export a
  concrete or dynamic wrapper for hosts. No host supplies method
  tables. Apply the same constraints to Wasm, native and CPython.

## Alternatives and costs

An interface parameter suffices for a consumer that needs only the
interface. A `using` callback also works when the caller can choose
the operation explicitly. A bound associates an operation with all
uses of one type parameter. This lets a helper return that type and
work on existing containers of it.

Monomorphization could remove many indirect calls at a code size cost.
This proposal uses the existing closure environment to pass operations
to a single checked body. It introduces some allocations and indirect
calls. A later optimizer can specialize a call with known methods.

## Compatibility

Unbounded declarations and their calling conventions stay unchanged.
No inheritance, extra nominal conversion, implicit collection copy or
new host ABI is introduced. The colon in a function's angle list was
previously rejected.

## Verification

Run the guide on all targets, then check identical types across
multiple inputs and results, unrelated method names, errors in unused
bodies, nested generic calls, imports, aliases, method references,
defaults and closures. Test Python class identity, dynamic dispatch
and exceptions on both Python hosts.

## Open questions

Multiple bounds per parameter and bounds on data declarations can
follow separately. A small interface can group several methods today.

## Decision and evidence

The local design discussion distinguished interface values from
concrete values used by a generic algorithm. Keeping the receiver
intact lets a caller use its fields after a generic call. A captured
table of operations makes the same rules work in callbacks and
default arguments. Nested searches reuse the same table within
a specialization and diagnose recursion.

The [bounds example](../tests/fixtures/interface_bounds.goo) and
[interface tests](../tests/cli/interfaces.rs) exercise type inference,
forwarding, name visibility, recursive calls, callbacks, invalid
specializations and the search limit. The guide runs on WebAssembly,
native Linux and CPython. The [Python client](../tests/fixtures/interface_models.py)
checks object identity and live dispatch in bytecode and native code.
