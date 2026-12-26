# RFC 0207 · Arithmetic with Python objects

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python imports](0141-python-imports.md), [native Python](0143-native-python.md), [operator protocols](0154-operator-protocols.md), [Python writes](0204-python-object-assignment.md)

## Problem

Expressions such as `x * scale + bias` occur throughout numerical
projects. Translating them to nested method calls obscures operand
order, especially when the right side supplies the operation. A
tensor result must retain its identity, device, dtype and gradient
history until the caller asks for a scalar.

## Guide

Import an opaque Python value and use the ordinary operator syntax.

```rust
use python::{PyObject, builtins as py};

fn score(x: PyObject, bias: float) -> PyObject {
  (2.0 * x + bias) / 4.0
}

fn main() {
  let x = py::int(7);
  println(float(score(x, 1.0)));
  let mut y = x;
  y += 3;
  println(int(x), int(y), int(20 - x), int(x ** 2));
}
```

```text
3.75
7 10 13 49
```

The result of `x + 1` has type `PyObject`, even when `x` holds a Python
integer. A binding such as `let n: int = x + 1;` fails. Use
`let n = int(x + 1);` to request a Goo integer explicitly. For a
tensor, leave the value opaque until a scalar is actually needed.

## Rules

- Add Python dispatch for unary `-` and `~` with a `PyObject` operand
  and for binary `+`, `-`, `*`, `/`, `%`, `**`, `<<`, `>>`, `&`,
  `|` and `^` when either operand is a `PyObject`. Include aliases.
  The other operand follows the [Python argument rules](0308-python-container-literals.md).
  For example, in `[1, 2] - x` a Python array can handle a list
  through reflected subtraction. Keep Python objects live, unwrap
  supported union payloads and protect stored Goo collections as
  for an ordinary call. Reject a Goo record without a Python
  representation. Goo never guesses a library-specific conversion.
- Preserve Goo precedence, associativity and existing operand typing.
  A Goo subexpression retains its own arithmetic, including `i32`
  wrapping. An existing Goo `#[protocol(add)]` on the left receiver
  retains priority and its declared signature. Do not infer an
  operator from unrelated names in a sibling file.
- Evaluate operands once in source order. Preserve the left value
  across the right expression, including when an operand rebinds a
  mutable local. Abandon the operation on an early exit or exception.
  Apply the ordinary Python operator to the evaluated operands. This
  includes reflected methods, subclass priority, `NotImplemented`
  fallback, true division and Python's own handling of shifts and
  powers. There is no Goo narrowing of a Python result.
- Return the original result as `PyObject`, including `None` or an
  object with its own gradient history. Propagate Python exceptions
  with normal context cleanup. Unsupported Python operand combinations
  can fail at execution time.
- On a mutable Goo local, `x += y;` continues to rebind `x` to the
  result of `x + y`, and likewise for the other compound operators.
  Do not invoke Python's in-place operator hooks. Keep existing Goo
  collection update rules and the restriction to plain `=` for a
  Python attribute or item. Use an explicit method when mutation of
  a live tensor is intended.
- Keep comparisons, membership, control conditions and logical operators
  unchanged. In particular use `bool(obj)` for a truth test. Use
  `tensor.matmul(other)` for matrix products. There is no change to
  `#macro_name(...)`, `$` parameters or `#[...]` attributes.

## Alternatives and costs

Explicit functions from Python's `operator` module remain useful for
passing an operation to a higher-order function. Direct operators
avoid a module lookup and use the host's ordinary dispatch. Keeping
an explicit `PyObject` operand distinguishes this path from static
Goo arithmetic. Python operations can run user code or allocate
large tensors. The host determines their costs and resource limits.

## Compatibility

Programs without a Python operand keep their existing behavior.
Python imports still require CPython bytecode, native hosting or
an extension. There is no new Wasm dependency or public C ABI.

## Verification

Check the guide, conversion errors, Goo protocol priority, mutable
locals and unchanged portable behavior. Exercise every operator,
reflected methods, exceptions, evaluation order, callbacks and
collection on CPython 3.12 through 3.14, in executable and library
forms. Compare tensor outputs, gradients and optimizer updates with
independent PyTorch calculations and check installed clients.

## Open questions

Tensor comparisons can yield non-scalar masks. Comparisons, in-place
operations and a dedicated matrix product spelling need separate
designs.

## Decision and evidence

The NumPy trials in [RFC 0308](0308-python-container-literals.md)
showed that an array and a list work in `np::add(x, row)` and should
take the same representations in `x + row`. The Python operator
chooses the operation and any broadcasting. Static list addition and
repetition retain their Goo semantics.

The [checker](../src/check/python.rs) keeps Python arithmetic opaque,
including the result of mixed scalar expressions. Operator results
participate in receiver lookup, even when a lexical function or a
built-in has the same name. CPython bytecode uses arithmetic
instructions. The [native bridge](../src/native/python.c) uses the
Python number API and releases converted inputs on errors.

[Both clients](../tests/fixtures/python_operators.py) verified
ordinary and reflected operations, identity, lexical collisions,
control flow, exceptions and callbacks under CPython 3.12 to 3.14.
The [trainer](../workloads/byte_lm/src/model.goo) uses these operators
for embeddings and normalization. Freshly installed clients matched
PyTorch logits, losses, gradients, weights and optimizer state.
Portable examples reproduced across debug and release builds.
