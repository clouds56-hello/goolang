# RFC 0277 · Resolve inherited Python members through plain metaclass stubs and scalar re-exports

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Python type sources](0259-python-type-sources.md), [Inherited methods](0260-python-inherited-methods.md), [Attribute reads](0261-python-attribute-reads.md), [Epoch parameters](0276-causal-epoch-parameters.md)

## Problem

Installed PyTorch metadata declares `Tensor.grad` on `TensorBase`.
A stub gives that base a metaclass declared as an empty subclass
of `type`. Goo abandons the inheritance search when it sees the
metaclass keyword. Even on the base itself, `requires_grad` stays
dynamic because its annotation imports a boolean type through
a second module. Both names are available without running Python.

## Guide

Save this one line as `flags.pyi` beside a standalone Goo file.

```pyi
from builtins import bool as Flag
```

Use this small `io.pyi` to describe part of the standard library.
The marker stands in for an extension's metaclass declaration.

```python
from flags import Flag

class Marker(type): ...
class IOBase(metaclass=Marker):
  closed: Flag
  def seekable(self) -> Flag: ...
class BytesIO(IOBase): ...
```

```rust
use python::io::BytesIO;

fn main() {
  let stream = BytesIO();
  if stream.seekable() && !stream.closed { println("open"); }
  stream.close();
  if stream.closed { println("closed"); }
}
```

```text
open
closed
```

`let status: int = stream.closed;` fails because the read gives
a `bool`. Use the flag directly in an `if`. With PyTorch type
sources, `let g: Tensor = p.grad;` also fails. Save the read once
and check it for `None` before using it as a tensor.

## Rules

- Keep the direct member and shadowing rules of RFC 0260. For a
  class in a `.pyi` with exactly one class keyword, `metaclass`,
  allow ordinary C3 lookup if the keyword denotes the built-in
  `type` or a plain marker declared in a stub. The metaclass
  itself contributes no instance members to that lookup.
- A marker is an undecorated, non-generic stub class whose only
  base is the built-in `type`, with no class keywords and a body
  containing only `pass` or `...`. Respect named imports, local
  bindings and shadowing. An unknown or ambiguous name, an
  additional base, executable class construction, a custom
  `mro`, or any other declared member leaves inheritance dynamic.
  A Python source class with class keywords keeps the existing
  conservative rule. A normal subclass in Python source may still
  inherit from a base described by a stub.
- Resolve imported annotations through the same bounded, unambiguous
  re-export lookup used for classes. When an import ends at a
  supported Python built-in scalar or `bytearray`, apply the usual
  rules for that annotation. Keep the difference between a missing
  name and an ambiguous star import. A re-export does not define a
  new Python class, change a Goo import, or evaluate an assignment.
- Interpret declarations in their defining modules. Keep receiver
  substitution for `Self` and use the same result for arguments,
  returns, fields and nested types. Existing local `#[pyi]` signatures
  still win. Missing type roots, conflicting definitions and
  exhausted lookup budgets give the existing dynamic fallback.
- No runtime metadata lookup is added. The bytecode and extension
  targets read the live Python value at the original operation,
  including overrides, exceptions and checks for stale annotations.
  Keep the Wasm restriction on Python imports.

## Alternatives and costs

A local view is useful when no type sources are available. Requiring
one for every documented attribute duplicates installed declarations.
Following every metaclass could apply the wrong order when Python
changes class construction. The empty stub is a narrow promise about
the declared interface. Its implementation can still differ, so
the existing runtime checks and the cost of those checks remain.

## Compatibility

A call or assignment accepted as dynamic can now fail checking when
type paths are enabled. For an optional gradient, keep the value in
a local and handle absence explicitly. Stabilizing a single read
also avoids observing a different value on the second access.
Offline builds can retain their local signatures. No syntax, wheel
layout or ABI change is needed.

## Verification

Run the guide and diagnostics on both targets. Check marker aliases,
shadowing, custom construction, ambiguous scalar exports, cycles,
nested signatures, runtime replacements, stale annotations and local
signatures. Compile and run a client of the installed PyTorch package
that uses `Tensor.grad`, `requires_grad` and inherited methods. Compare
with Python for live CPU gradients and test the existing epoch both
with and without installed annotations.

## Open questions

Metaclasses with methods, general Python type aliases and execution
of arbitrary class factories remain outside this decision.

## Decision and evidence

Implemented following local discussion and Codex self-review.
Two isolated probes were needed. The base's gradient already
resolved, while its scalar annotation stopped at another module.
The [reader](../src/resolve/pyi/reader.rs) now checks the stub body
before collecting members. The [inheritance search](../src/resolve/pyi/sources/hierarchy.rs)
resolves the metaclass under the existing budget. [Scalar imports](../src/resolve/pyi/sources.rs)
participate in the same ambiguity checks as ordinary re-exports.

The [CLI suite](../tests/cli/python_metaclasses.rs) reproduces both
misses, runs the guide and checks stale properties, exception
identity, shadowing, local declarations and ambiguous names.
The [PyTorch example](../docs/python.md#read-a-live-tensor-gradient)
runs on both hosts in CPU FP32 and FP64. It observes the original,
replaced and cleared gradient, including shared and unused weights.
All twenty workspace packages and workloads checked with installed
type paths. The stricter rules caught a second read in [chunked loss](../workloads/causal_epoch/src/chunked.goo)
and an unguarded read in the Linear example. Both now use a local
and handle absence. The epoch matches the Python reference with
and without installed type sources.
