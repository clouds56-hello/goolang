# RFC 0266 · Describe distinct Python objects with named views

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Imported classes](0256-python-class-types.md), [Python signatures](0257-python-call-signatures.md), [Self](0260-python-inherited-methods.md), [Field reads](0265-python-attribute-signatures.md), [Byte predictor](0264-byte-predictor-migration.md)

## Problem

Two PyTorch models can both be `nn.Module` instances with different
children. Declaring `embedding` for every module in a file cannot
describe both. A caller of `make_model()` also needs to know what
`model.embedding.weight` means in a different file. Python must
still control registration, hooks, replacement and gradients.

## Guide

A view gives one use of a Python class a name in Goo. This example
uses Python's `SimpleNamespace` to hold two different kinds of data.

```rust
use python::types::SimpleNamespace as Namespace;

#[pyi]
type Run: Namespace {
  model: Layer;
}

#[pyi]
type Label: Namespace {
  model: str;
}

fn main() {
  let run = Namespace()$Run;
  let label = Namespace()$Label;
  run.model = Namespace(weight: 6);
  label.model = "goo";
  println(label.model.upper(), run.model.weight + 1n);
}

#[pyi]
type Layer: Namespace {
  weight: int;
}
```

```text
GOO 7
```

A function expecting `Run` rejects `label`, even though both
objects use the same Python class. Pass `run` instead. If an
object comes from a dynamic source, use `value$Run` to check the
class and select the view. It is still the same Python object.

## Rules

- Declare `#[pyi] type Name: Class { ... }` or use `#[pyi] pub type`
  to export the type. The base must resolve to one imported Python
  class, directly or through a Goo type alias. A view is a nominal
  type. Ordinary aliases for it still expand transparently.
  Apply normal package visibility, qualification, re-export,
  declaration order and shadowing rules. Do not introduce a value,
  constructor or new class in Python.
- Use the member syntax of `#[pyi] impl` inside the declaration.
  Require at least one field, method or `#[protocol(call)]`.
  Disallow `new` constructor signatures, type parameters and
  additional impl blocks for the view. Resolve referenced types
  in the declaring file. `Self` here denotes the view. Fields can
  refer to another view or back to this one through a Python object.
- The view carries its declared signatures to other files, including
  when obtained through a function result. A named member takes
  precedence over a file-local declaration on the underlying class,
  then source discovery. Use the original class for undeclared
  operations. A Python `typing.Self` result preserves the receiver's
  view. An explicit class result and `Self` in a standalone
  `#[pyi] impl Class` retain their declared class.
- Check the base class at the same boundaries as an imported class.
  Reading a member later retrieves it once and checks the current
  result. Do not access attributes at view creation. A missing or
  invalid member can fail when used. Python handles writes, bound
  methods, descriptors and the invocation of callable children.
  A saved reference retains the object that was read. No wrapper,
  copied attribute map or implicit constructor call is involved.
- A view may pass as the underlying class or `PyObject`. Prefer an
  exact view overload over its class, then over `PyObject`. A class
  reference or a different view needs an explicit `$Name` to select
  this view. A dynamic `PyObject` can enter a view-typed binding
  with the usual instance check. Python class parameters discovered
  from source also recognize the underlying class.
- Use the same runtime class path for public Python calls, checked
  results, containers, saved callables and callbacks. For checked
  unions require distinct underlying class paths. Two views of one
  class cannot be distinguished by a Python instance test. Keep
  ordinary tagged Goo unions and their narrowing rules.
- Bytecode and native extensions use the original Python objects.
  Checking never imports a library. Wasm rejects Python imports.

## Alternatives and costs

A Goo record containing each child would keep stale children after
replacement. Declaring a Python subclass requires a change in the
host project. A file-local signature is enough for one kind of
receiver in a single file. A view gives a reusable name to the
assumptions. It still relies on the developer choosing the right
view. Two models may share a base class and differ only at a later
read. Eager validation would run getters and could prevent setting
up the children in the first place.

## Compatibility

The new syntax is confined to `#[pyi]` declarations. Ordinary Goo
types and Python imports retain their meaning. Only a view's base
class and the classes used by live operations need runtime imports.

## Verification

Exercise the guide, declared and discovered calls, aliases,
cross-package use, same-name types, declaration order, scope,
overloads, lazy validation, errors, identity, optional members and
callbacks. Verify hook ordering, replacement and gradients on two
real PyTorch models with different children in the same file, both
with and without installed type information.

## Open questions

Generic views, inference from assignments and declaring a Python
subclass from Goo are separate decisions.

## Decision and evidence

Implemented after local discussion and Codex self-review. Using
the base class for instance checks keeps initialization and hooks
under Python's control. Choosing a view explicitly avoids guessing
from assignments or evaluating getters during a check.

[Compiler and client tests](../tests/cli/python_views.rs) exercise
the guide, package exports, aliases, signatures, rejected programs,
optional fields, callbacks, overload ranking and inherited `Self`.
The [two-model comparison](../tests/fixtures/torch_views.py)
verified parameter identity, live replacement, hook order, outputs
and gradients on bytecode and native extensions with discovery on
and off. The [usage example](../docs/python.md#give-a-python-object-a-named-view)
runs on both hosts.
