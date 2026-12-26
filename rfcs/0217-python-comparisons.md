# RFC 0217 · Rich comparisons with Python objects

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Structured equality](../docs/language.md#comparing-structured-values), [Python arithmetic](0207-python-arithmetic.md), [Python indexing](0209-python-slices.md)

## Problem

In a Python training loop, `labels != -100` selects scored tokens.
Some comparisons return a tensor, some return a custom object and
some return a Python boolean. Forcing any such result to be a Goo
`bool` can discard the mask, invoke user code or raise an exception.

## Guide

Keep the comparison result as a `PyObject`. Call `bool` explicitly
when the next operation needs one truth value.

```rust
use python::{PyObject, builtins as py};

fn repeated(value: PyObject) -> PyObject {
  value == value
}

fn main() {
  let label = py::int("12");
  let same = repeated(label);
  println(bool(same), bool(label >= 10), bool(20 > label));
}
```

```text
true true true
```

With a Python tensor, use the result as an index.

```rust
use python::PyObject;

fn scored(logits: PyObject, labels: PyObject) -> PyObject {
  logits[labels != -100]
}
```

A bare condition such as `if label > 10 { ... }` fails when
`label` is a `PyObject`. Use `if bool(label > 10) { ... }` for a
scalar. For a mask, choose the reduction explicitly, for example
`bool((labels != -100).any().item())`.

## Rules

- For `==`, `!=`, `<`, `<=`, `>` and `>=` with at least one
  `PyObject` operand, use Python rich comparison. The other
  operand follows the same [Python argument rules](0308-python-container-literals.md)
  as [Python arithmetic](0207-python-arithmetic.md). For example,
  `x == [1, 2]` can produce a NumPy mask. Two ordinary Goo lists
  retain Goo structural equality.
- Preserve Goo parsing and precedence. Evaluate each operand once,
  left before right. Preserve ordinary control flow and exception
  behavior. Use Python's operation for the exact comparison,
  including strict subclass priority, reversed ordering,
  `NotImplemented` fallback and exceptions. `!=` can have its own
  result. Even two references to the same object can call `__eq__`.
- Return the original object with Goo type `PyObject`. Never
  automatically inspect its truth value. Preserve nested Python
  calls, captures, method lookup, indexing and gradient history.
  Explicit `bool` conversion still asks Python for a truth value.
- Keep Goo `is` type tests, `in`, `&&`, `||`, `!` and conditions
  unchanged. For Python identity checks use `operator::is_`. Equality
  with `None` can execute Python code.
- Keep comparison of two static Goo operands unchanged. Static
  structured comparison still requires each component to have
  a Goo boolean equality result. A list of Python objects does
  not gain a structural comparison. Compare individual objects
  and choose how to reduce their results.

## Alternatives and costs

Named operations such as `tensor.eq(other)` still work and can
be convenient as callbacks. Direct rich comparisons also work
with numerical arrays and user-defined operators. Implicit
conversion would conflate an array mask with a condition. Explicit
conversion keeps this choice visible at use sites.

## Compatibility

This adds meaning to previously rejected Python expressions.
The [structured comparison rules](../docs/language.md#comparing-structured-values),
ordinary Goo protocols and portable targets keep their behavior.
Both Python hosts use the selected CPython interpreter.

## Verification

Run both hosts on CPython 3.12, 3.13 and 3.14. Check every operator,
strict subtypes, identity, truth traps, scalar conversion, evaluation
order, early exit, cleanup, reentry, lexical resolution and invalid
static comparisons. Use real tensor and array masks and check
gradients, wheel installs, native conformance and portable examples.

## Open questions

Dynamic membership and chained comparisons require their own rules
for the result type and number of truth tests.

## Decision and evidence

Implemented the six comparisons on explicit Python operands. The
bytecode emitter requests the rich result, and the native host uses
`PyObject_RichCompare`. Static equality and conditions keep their
existing requirements.

[Python clients](../tests/fixtures/python_comparisons.py) on CPython
3.12, 3.13 and 3.14 preserved result identity, dispatch order,
exception identity and lifetimes on both hosts. [Compiler checks](../tests/cli/python_comparisons.rs)
cover explicit truth conversion and rejection of unsupported
structural equality. [NumPy and PyTorch](../tests/fixtures/python_masks.py)
produced matching masks, selected values and gradients. The training
workload now uses direct comparisons for token counts, prediction
scores, stopping and distributed label checks.
