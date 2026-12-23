# RFC 0269 · Check Python item reads

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Indexing protocol](0154-operator-protocols.md), [Python signatures](0257-python-call-signatures.md), [Live attributes](0265-python-attribute-signatures.md), [Named views](0266-named-python-views.md)

## Problem

A PyTorch transformer keeps its layers in a `ModuleList`. A caller
can know the type of `block.self_attn.out_proj.weight` and still
lose it when the expression starts with `model.layers[0]`. The
container can also be edited while the program runs. Copying all
its elements into a Goo list would miss replacements.

## Guide

Use the existing `getitem` protocol name to describe what a
single item read accepts and returns. This example uses only
Python's standard library.

```rust
use python::collections::UserList;
use python::types::SimpleNamespace as Layer;

#[pyi]
type Layers: UserList {
  #[protocol(getitem)]
  fn at(self, _: int) -> Layer;
}

#[pyi]
impl Layer {
  width: int;
}

fn main() {
  let stack = UserList([Layer(width: 32), Layer(width: 64)])$Layers;
  let first = stack[0];
  stack[0] = Layer(width: 48);
  println(first.width, stack[0].width, stack[-1].width);
}
```

```text
32 48 64
```

The saved layer still has width 32. A new read sees the replacement.
`stack["0"]` fails during checking because this view requires an
integer key. Write `stack[0]` instead. Python handles negative
indices and out-of-bounds exceptions.

## Rules

- Allow `#[protocol(getitem)]` on a signature in a named Python
  view or a file-local `#[pyi] impl`. Require `self`, one required
  key and a live result type as for Python attributes. Reject a
  second signature for this role on the same receiver. The
  signature name does not create a Python or Goo method.
- For `receiver[key]` use the view signature first, then the
  file-local class signature, then a discovered `__getitem__`
  method. Use the same argument hints, overload evidence, source
  locations, inherited `Self` and runtime result checks as for a
  Python call. A method declaration alone describes an ordinary
  dot call. A dynamic receiver retains dynamic lookup.
- Preserve identity for class results. Check scalar values, fixed
  tuples and supported unions on read. Preserve [live Python containers](0306-live-python-containers.md)
  for supported annotations. Reject an explicit result type that would
  silently copy the object. Use `PyObject` to carry a dynamic
  result. Unknown results and ambiguous overloads stay dynamic.
- Evaluate the receiver once and the key once, in that order.
  Perform the original Python item read. Do not look up a bound
  method or access an attribute named after the Goo signature.
  Propagate Python exceptions and report invalid results at the read.
- Keep Python assignment, slice syntax and comma-separated axes
  unchanged. A parenthesized tuple is one key. The protocol says
  nothing about iteration or the types accepted by a setter.
  Retain the existing Goo collection and indexing rules.
- Use the same behavior on bytecode and native Python hosts.
  Checking uses no interpreter. Wasm rejects Python imports.

## Alternatives and costs

A postfix check such as `layers[i]$Block` still works for a
single read. A signature lets multiple callers share that choice.
An annotation describing all `ModuleList` instances as one layer
type would be wrong for a heterogeneous model. A named view limits
the assumption to the stack where it applies. Checks add a class
test on each read.

## Compatibility

Existing untyped reads keep Python behavior. Source discovery may
expose a wrong key or stale result type. Use a dynamic receiver to
keep an intentionally dynamic operation. Neither Python host needs
a new runtime operation or wheel format.

## Verification

Run the guide and test aliases, cross-file views, precedence,
overloads, inherited calls, diagnostics, live mutation, key order,
negative keys, wrong results, original exceptions and dynamic
containers. Read a real PyTorch transformer stack on both hosts
with and without installed type information. Verify hook behavior,
parameter identity, child replacement and gradients.

## Open questions

Iteration, typed slices, comma-separated tensor axes and setter
signatures are separate decisions.

## Decision and evidence

Implemented after local discussion and Codex self-review. Keeping
Python's item operation preserves special method lookup and the
original exception. A read of a mutable row must keep the original
object so a later nested assignment reaches the container. The
signature applies only to the single-key read.

[Compiler and client tests](../tests/cli/python_items.rs) cover
the guide, imported views, aliases, overloads, live rows, evaluation
order, errors and checking without an interpreter. The [transformer
comparison](../tests/fixtures/torch_items.py) checks the original
weights, replacement, hooks, outputs and gradients on both Python
hosts with source discovery enabled and disabled. The [runnable
example](../docs/python.md#read-python-items-by-key) reads the
first layer's attention weight.
