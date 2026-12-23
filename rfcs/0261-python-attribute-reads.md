# RFC 0261 · Infer Python attribute and property reads

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python type sources](0259-python-type-sources.md), [Inherited methods](0260-python-inherited-methods.md), [Python writes](0204-python-object-assignment.md)

## Problem

Python libraries frequently expose data as an attribute. PyTorch
annotates `Linear.weight` as `Tensor` and `Module.training` as
`bool`. Goo loses that information on a read. A property has the
same surface syntax and can perform work every time it is read.

## Guide

Save this `pathlib.pyi` beside a standalone Goo program.

```python
from typing import Self

class PurePath:
  @property
  def parent(self) -> Self: ...
  @property
  def name(self) -> str: ...

class Path(PurePath): ...
```

```rust
use python::pathlib::Path;

fn main() {
  let folder = Path("runs/weights.bin").parent;
  println(folder.name.upper());
}
```

```text
RUNS
```

`folder` is a `Path`. The expression `folder.name` reads a string.
Writing `let n: int = folder.name;` is an error. Use the string
directly, or convert its contents explicitly if it holds a number.

With installed PyTorch annotations, `let w = layer.eval().weight;`
keeps the actual parameter as a `Tensor`. `layer.training` can be
used directly as a condition.

## Rules

- Infer a read on a Python class instance from an annotated class
  field, a direct annotated assignment to the receiver inside an
  ordinary `__init__`, or the annotated result of a plain
  `@property` getter. Use the first positional parameter as the
  receiver. A same-name property setter or deleter preserves its
  getter. A method, class variable marked `ClassVar`, unknown
  decorator or ambiguous rebinding gives no field type.
- Follow [inherited lookup](0260-python-inherited-methods.md).
  Resolve the annotation in the declaring module. Bind `Self`
  to the receiver. An overriding member hides the entire inherited
  member. Honor a file-local `#[pyi]` method for that name.
  Leave module attributes and reads from `PyObject` dynamic.
- Infer scalars, Python class references and fixed tuples made
  of these types. Preserve [live Python containers](0306-live-python-containers.md)
  for supported annotations. Leave results that would require a
  mutable snapshot dynamic so callers can update the original object.
- Obtain the attribute exactly once per read. Preserve Python
  descriptor execution and exceptions. Check the resulting value
  using the existing Python boundary. For a call through an
  attribute of a known Python class, use that class's `__call__`.
  A known scalar or tuple cannot be called. Preserve dynamic calls
  for unknown attributes.
- Assignment still passes the value to Python. A property can
  accept different types for reading and writing. Do not evaluate
  a getter to perform an assignment. Do not cache attribute values.

## Alternatives and costs

Converting every annotated container would break mutations such as
`model.history[0] = x;`. A live typed view of a Python collection
would need separate rules for aliasing and iteration. Recognizing
arbitrary descriptors would require substantially more information
about Python code executed at access time.

## Compatibility

A read can now expose a static error or fail a runtime check against
stale metadata. Use a dynamic receiver for an intentionally dynamic
operation. Both Python hosts share these rules. Wasm still rejects
Python imports. The compiler only reads source files.

## Verification

Run the guide on both hosts. Check inheritance, aliases and `Self`,
getter and setter effects, exception identity, bad values, callable
fields, shadowing and mutable containers. Check the actual weights,
mode, hooks and gradients of a PyTorch layer.

## Open questions

Typed writes and support for additional descriptor protocols are
separate extensions.

## Decision and evidence

Implemented after local discussion and Codex self-review.
Keep mutable containers live to preserve writes through attributes.
[Tests](../tests/cli/python_attributes.rs) cover the guide, setters,
getter order and exception identity, shadowing, aliases, callable
fields and stale annotations on both hosts. The [PyTorch integration
test](../tests/cli/python_types.rs) checks the identity of
`Linear.weight`, inherited `training`, live hooks and gradients.
