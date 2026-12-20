# RFC 0260 · Infer inherited Python methods and bind `Self` to the receiver

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python type sources](0259-python-type-sources.md), [Python classes](0256-python-class-types.md), [Python signatures](0257-python-call-signatures.md)

## Problem

PyTorch declares `Linear.forward` on `Linear` and `eval` on `Module`.
Goo can infer `Tensor` for `layer.forward(x)` but loses the type of
`layer.eval()`. Repeating type checks on an ordinary method chain
makes migration harder.

## Guide

Save this small `pathlib.pyi` beside a standalone Goo program.
The installed Python standard library supplies the implementation.

```python
from typing import Self

class PurePath:
  def with_suffix(self, suffix: str) -> Self: ...
  def as_posix(self) -> str: ...

class Path(PurePath): ...
```

```rust
use python::pathlib::Path;

fn main() {
  let file = Path("weights.tmp").with_suffix(".bin");
  println(file.as_posix().upper());
}
```

```text
WEIGHTS.BIN
```

`file` has type `Path`. Calling `with_suffix(false)` is a type
error. Supply a string as above.

With [installed annotations](../docs/python.md#use-an-installed-library),
`let y = layer.eval().forward(x);` can keep a `Linear` through
`eval` and infer `Tensor` for `y`. A call to `layer(x)` still
uses Python's invocation protocol with its hooks.

## Rules

- Start from the imported class and the type sources of the calling
  package. A file-local `#[pyi]` signature on the receiver still wins.
  Choose a directly declared member before consulting the bases.
  An untyped override, a decorated method with unknown behavior or a
  class attribute of the same name hides an inherited signature.
- For plain named bases, resolve aliases and re-exports in the
  module that declares the class. Use Python's C3 method resolution
  order. Start with the class, then merge the bases' orders and the
  direct base list. Take the first head that occurs in no other
  list's tail. Remove that head from all lists that start with it.
  Repeat until all lists are empty. Class identity for this lookup
  comes from the defining module and name.
- Fall back to dynamic lookup if constructing the order requires
  a missing, cyclic or unsupported base, repeated direct bases, an
  inconsistent merge, custom class construction or more than the
  lookup budget. A known direct member is still usable. A subclass
  constructor always returns the subclass and can inherit `__init__`
  parameters. An instance call can inherit `__call__`.
- Interpret annotations in the declaring module. `typing.Self`,
  `typing_extensions.Self` and their quoted forms refer to the
  statically known receiver at every nesting depth. An explicit
  base name continues to denote that base. Keep the receiver's
  public import path even when a class has been re-exported.
- Use the same signature in inference, overload selection and
  lowering. Check fixed arguments at the call site. Identify the
  defining source in diagnostics. The actual method is read once
  from the Python instance. Preserve its overrides, evaluation
  order and exceptions. Validate the result, including `Self`,
  through the existing Python boundary.

## Alternatives and costs

Single inheritance alone covers many libraries. A depth-first walk
can select the wrong declaration in a diamond. A bounded C3 merge
handles shared ancestors and costs one cached lookup per class.
Reading a live Python method resolution order would execute code
during compilation and require a matching interpreter.

## Compatibility

Previously dynamic inherited calls can acquire argument diagnostics
and checked results. The existing `type_paths = []` setting disables
discovery. Goo's nominal assignment and method rules stay unchanged.
Bytecode and native Python hosts share the type rules. Wasm still
rejects Python imports.

## Verification

Run the guide on both hosts. Check direct and inherited overrides,
constructor and call signatures, invalid argument labels and types,
diamonds, aliases, cycles, incomplete metadata and wrong runtime
results. Verify the real PyTorch chain, hooks and gradients.

## Open questions

Descriptors, field annotations and overload sets need separate rules.

## Decision and evidence

Implemented after local discussion and Codex self-review. A bounded
C3 merge handles diamonds while a failed lookup still permits
direct methods. [Inheritance tests](../tests/cli/python_inheritance.rs)
exercise the guide on both hosts, negative diagnostics, dispatch,
shadowing, fallback and receiver checks. The [installed PyTorch
test](../tests/cli/python_types.rs) checks `train`, `eval`, `forward`,
live hooks and gradients.
