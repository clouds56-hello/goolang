# RFC 0284 · Unannotated parameters in Python functions

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Python imports](0141-python-imports.md), [Python arguments by name](0183-python-keyword-arguments.md), [Export defaults](0184-python-default-arguments.md), [Class checks](0256-python-class-types.md)

## Problem

A Python project can have useful tests long before it has annotations.
Moving `def add(a, b): return a + b` to Goo currently requires the
author to choose types for both arguments and the result. Choosing
`int` rules out lists and tensors. Three `PyObject` annotations keep
Python dispatch but also require a type import and prevent an ordinary
Goo call such as `add(1, 2)`.

## Guide

Save this module as `ops.goo`.

```rust
pub fn add(a, b) { a + b }

pub fn repeat(value, count: int) { value * count }

pub fn checked(a, b) -> int { add(a, b)$int }
```

Build it with `goo build ops.goo -t python -o ops.pyc` and use a
matching interpreter. A native extension built with `-t extension`
accepts the same calls.

```python
import ops

assert ops.add(2, 3) == 5
assert ops.add(b=[2], a=[1]) == [1, 2]
assert ops.repeat("go", count=2) == "gogo"
assert ops.checked(2 ** 80, 1) == 2 ** 80 + 1
try:
  ops.checked("a", "b")
except TypeError:
  pass
else:
  raise AssertionError("a string passed an integer check")
```

A Goo caller can use `println(add(20, 22));` on a Python host. The
inferred result is a live Python object. Writing `let n: int = add(1, 2);`
fails to check. Write `add(1, 2)$int` for a checked integer, or use a
fully typed function for portable arithmetic.

## Rules

- A simple parameter name in an ordinary function or method may omit
  `: Type`. Each omission accepts a Python value. Bind the original
  object inside the function and use ordinary Python attribute, item
  and operator dispatch. Do not infer a type from the first caller
  or from a default value. Keep the current receiver, pattern, `using`
  and lambda rules. Require explicit parameter types for overloads,
  host bindings, declared Python bindings, kernels and protocol methods.
- When at least one input omits its type, an omitted result accepts a
  Python value too. A bare return or fallthrough gives Python `None`.
  A tail expression or `return expr;` supplies the result. A written
  `-> T` keeps the usual Goo rules. A fully annotated parameter list
  with no result annotation normally returns `()`. In either case
  a body using postfix `!` infers a Goo `Result` under
  [RFC 0299](0299-failure-propagation.md).
- Keep all explicit types, including `PyObject`, as strict as before.
  Use the existing class checks, `$T` checks and conversions. A type
  omitted in one position gives no other written position permission
  to accept an incompatible value. Calls retain Goo arity, names,
  lexical scope and declaration order independence. Python callers
  get default arguments through the existing `#[python(defaults)]`.
- A saved function keeps its omitted inputs. A caller may narrow such
  an input to `PyObject` in a written function type. Calls through
  that reference then require an existing Python object. A callback
  exported with `PyObject::callback` or `PyObject::named_callback`
  accepts arbitrary Python values in the omitted positions.
- At an omitted input or result, keep live Python references unchanged,
  including Python containers, subclasses and tensors. Pass supported
  Goo scalars and tuples in their Python representation. Keep a
  [directly boxed shareable dictionary](0305-shared-python-dictionaries.md)
  live. Snapshot other mutable Goo collections at this boundary.
  Preserve live Python objects inside them. Build [fresh container
  literals](0308-python-container-literals.md) directly in an omitted
  slot. A Goo unit value becomes `None`. Reject types without
  a Python representation. Keep Python exceptions and reflected
  operator dispatch intact.
- Omission requests a Python host without binding a name, reading
  Python code or importing a module. Even an unused declaration makes
  the package graph depend on Python, like a type-only Python import.
  Bytecode, native executables hosting Python and extension modules
  agree. A Wasm build diagnoses the dependency. Adding explicit types
  to the last such function restores portability if the rest of the
  graph is portable.

## Alternatives and costs

Inferring different implementations from Goo call sites could produce
faster portable code. A Python caller can supply previously unseen
classes, and specialized arithmetic can differ from Python even for
integers. Choosing a single Python implementation keeps one behavior
across callers. This costs Python dispatch and makes accidental omissions
visible at a portable build. Explicit signatures still give portable
code a fixed contract.

An attribute could select dynamic dispatch for a whole function.
Omitted types let the author add one contract at a time. The remaining
Python dependency is local to the signatures and imports that need it.

## Compatibility

Well-formed signatures retain their meaning. Ordinary `self` in a
method does not activate these rules. No new keyword, implicit import
name, wheel format or Python source generator is needed.

## Verification

Check the guide and rejected assignment, direct and saved Goo calls,
mixed signatures, methods, defaults, early returns, callbacks, forward
calls and imports. Compare Python operators, exceptions, mutable
object identity and PyTorch gradients on bytecode and a native
extension. Verify native executables, diagnostics on Wasm, offline
checking and fully typed builds on all targets.

## Open questions

Portable inference for omitted parameters and general changes to
Goo dictionary semantics are independent decisions.

## Decision and evidence

Implemented for incremental migration. Leaving out a type requests
Python behavior for that position. During local review a result hint
incorrectly reached a generic call and changed its inferred arguments.
The checker now converts each completed result after the expression
has inferred its own types. A generic callback also infers `PyObject`
for an omitted input, keeping the permission to box Goo values local
to direct calls and saved unannotated functions.

The [CLI tests](../tests/cli/python_dynamic.rs) run the guide on
bytecode and native extensions, check explicit contracts, and exercise
package visibility and target diagnostics. The guide also passed as
installed bytecode and extension wheels on CPython 3.12, 3.13 and
3.14. The [Python client](../tests/fixtures/python_dynamic.py)
checks reflected operators, exception identity, callback defaults,
live objects and snapshots of nested collections. A CPU PyTorch test
compares gradients and verifies dictionary lookups and model hooks.
An experiment with the [training loop](../workloads/causal_epoch/src/training.goo)
combined these parameters with checked options and a typed epoch report.
