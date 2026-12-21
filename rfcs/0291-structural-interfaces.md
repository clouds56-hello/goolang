# RFC 0291 · Structural interfaces

**Status** Implemented
**Opened** 2026-12-21
**Related work** [File modules](0082-file-modules.md), [Uniform calls](0083-uniform-calls.md), [Contextual callbacks](0134-contextual-callbacks.md), [Protocol methods](0151-protocol-methods.md), [Unannotated parameters](0284-unannotated-python-functions.md), [Python sequences](0290-python-sequence-reads.md)

## Problem

Two independently written models have the same `forward` operation.
One is a Goo struct, the other a Python object. An algorithm should
state the operation once. Requiring a common base class excludes
existing libraries. Using a dynamic object throughout loses information
about both the input and the result. Converting either model can lose
its identity, its state or the gradient history of a tensor.

The same question comes up for collections. A Python class, a Goo
record, a type alias and a contract describing a few operations have
different jobs. Adding a compiler type for every useful combination
of operations would keep those decisions out of library authors' hands.

## Guide

Save this as `model.goo` and run `goo run model.goo`.

```rust
fn twice(model: Model<i32>, x: i32) -> i32 {
  model.forward(model.forward(x))
}

interface Model<T> {
  fn forward(self, x: T) -> T;
}

struct Shift { by: i32 }

impl Shift {
  fn forward(self, x: i32) -> i32 { x + self.by }
}

fn main() {
  let model = Shift { by: 2 };
  println(twice(model, 3), model.by);
}
```

```text
7 2
```

The caller still has a `Shift`. Inside `twice` the parameter exposes the
declared `forward` signature. Writing `model.by` there is an error even
if every caller happens to pass a `Shift`. A second struct with the
same fields still cannot substitute for a `Shift` parameter.

This model fails the check at `twice(Wrong {}, 3)`.

```rust
struct Wrong {}

impl Wrong {
  fn forward(self, x: i32) -> str { str(x) }
}
```

Return an `i32` or change the algorithm's contract. An unrelated free
function named `forward` cannot make up for a missing method.

Use the same algorithm on a Python host. Add this entry point to the
first example and build a module with `goo build model.goo -t python`.

```rust
pub fn run(model, x: i32) -> i32 {
  twice(model, x)
}
```

Python can pass any object. Goo calls its `forward` method twice,
checking the result each time. A missing member, a descriptor that
raises and a wrong result fail at the operation that needs it. Passing
a model to an algorithm that takes an early exit performs no lookup.

## Rules

- `interface Name<T> { fn method(self, x: T) -> T; }` is a type
  declaration. Apply normal package collection, visibility, import,
  alias and type argument rules. The word `interface` introduces a
  declaration at item position. Existing local identifiers keep working.
- Require at least one method. Each has a unique name, a receiver
  written `self`, zero or more named and explicitly typed positional
  inputs, and a result (unit when omitted). The semicolon ends the
  signature. There are no fields, bodies, default arguments, method
  type parameters, inheritance clauses or explicit implementation
  lists. The parameter names document positions. Only the method name
  participates in matching.
- An interface is a type that can describe many representations.
  A struct, enum or imported Python class keeps its own identity. An
  alias expands to its underlying type. An interface has no constructor,
  field layout, class test or `impl` block of its own.
- Check conformance where a value is expected to have an interface
  type, including function arguments, local annotations and returns.
  Evaluate the expression once. For each requirement, substitute the
  interface arguments and look up a visible receiver method at the
  conversion site. Use an unambiguous signature with the same
  positional types and result. A matching generic receiver can supply
  its usual type arguments. Check unused requirements too.
- For a single call signature, an unambiguous Goo method can supply
  missing interface arguments. A declared Python result can also
  supply a type. With no such evidence use another argument, a result
  annotation or explicit type arguments. Dynamic Python values never
  run code to inform inference.
- An interface value can supply another interface whose methods it
  exposes with matching signatures. Never recover extra operations by
  inspecting the underlying value. Support both dot calls and ordinary
  uniform calls, with the same receiver priority as other methods.
  Merely importing a function, or defining a field that holds a
  callback, does not grant conformance. Call methods positionally.
- Check bodies against their declared types even when unreachable.
  Lexically available helpers can still accept an interface parameter.
  Conversion happens at the value in context. There is no recursive
  adaptation of an existing mutable list, implicit class cast or
  interface-based search for an overload. Use an annotated local to
  choose an interface explicitly when a call is ambiguous.
- On a Python receiver consult file-local `#[pyi]` declarations and the
  existing static reader at the conversion site. Reject known signature
  conflicts. Permit missing or dynamic information. Use ordinary bound
  attribute lookup and positional calls at each invocation, letting
  Python enforce dynamic argument binding. Check each actual result
  against the required return type with the usual live class checks
  and checked scalar and container representations. Unit discards a
  result. The types crossing this boundary must be supported by the
  Python bridge. Never call `hasattr`, enumerate members, execute a
  method or inspect a dynamic signature to decide conformance.
- A dynamic object is still dynamic before the conversion. An interface
  promises the operations the algorithm may request. It cannot prove
  in advance that arbitrary Python code will implement them. `$Class`
  remains a runtime type check and `.as::<T>()` a conversion.
- Use the original receiver together with compiler-selected calls.
  The implementation may allocate a small dispatch record. Do not
  copy receiver contents. Use normal closure lifetimes and garbage
  collection. Support pure Goo on Wasm, native and CPython. Only
  programs using Python need the Python host. Interface-bearing
  signatures are for Goo callers. Expose a concrete or unannotated
  wrapper at a host boundary. Keep internal dispatch data out of host
  signatures and generated Python stubs.

## Alternatives and costs

A nominal interface with an explicit implementation for each receiver
offers an obvious place for adaptations. It also requires editing or
wrapping third-party classes. Structural checking permits independent
libraries to cooperate. Matching names can still have different
meanings, so authors should prefer small, specific contracts.

Specializing a body for every concrete argument could remove indirect
calls. It can also let implementation details leak into the body and
grow code size. Checking a single body with an explicit set of
operations makes the contract reviewable. The cost is a dispatch
record and an indirect call. `using` remains appropriate when callers
should choose an algorithm or supply a free function explicitly.

## Compatibility

The new declaration is opt-in. `use python::collections::abc::Sequence;`
keeps its checked Python ABC and lazy item reads. A new interface named
`Sequence` has the usual module scope. Import one under an alias to use
both. There is no implicit list conversion or change to Python
inheritance, ordinary `impl` lookup or snapshot semantics.

## Verification

Run the guide on all three targets. Exercise imports in either file
order, generic receivers and contracts, aliasing, saved values,
matching method priority, missing and private operations, incorrect
results and invalid declarations. Compare Python bytecode and extension
behavior for late lookup, exceptions, known and unknown signatures,
repeated calls, identity and a CPU PyTorch model with gradients.

## Open questions

Separate follow-ups cover `T: Model` when the caller needs to retain
the same concrete type throughout a generic algorithm, and protocol
roles for list indexing and length. Further candidates include named
arguments, variance, method-level generics and exposing structural
parameters directly in generated Python interfaces.

## Decision and evidence

Local discussion favored keeping concrete identities, sharing
operations structurally and validating dynamic results on use.
The implementation stores the receiver and one unbound callable per
requirement. This leaves the receiver intact, allows a smaller
interface to reuse the same calls and makes each method available
to `using` with the usual precedence. Public APIs containing these
records, even through recursive types, remain available to Goo alone.

The [interface tests](../tests/cli/interfaces.rs) run this guide on
Wasm, native Linux and CPython. They check declaration and import
order, static signature errors, visibility and both Python hosts.
The [Python client](../tests/fixtures/interface_models.py) observes
descriptor lookup, method replacement and collection after a saved
callback is dropped. The optional [PyTorch example](../docs/python.md#call-a-model-through-an-interface)
preserves identity through `Identity` and gradients through `Linear`.
