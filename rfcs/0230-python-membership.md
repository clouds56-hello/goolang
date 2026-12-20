# RFC 0230 · Membership with Python objects

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python iteration](../docs/python.md), [comparisons](0217-python-comparisons.md), [Goo operators](../docs/language.md#operators)

## Problem

Training code often needs to recognize an optional batch field or
reject a parameter that occurs twice. At present it has to import
`operator` and write `bool(operator::contains(inputs, "labels"))`.
Goo already has membership expressions. Python defines membership
even for objects without a method named `contains`.

## Guide

```rust
use python::{PyObject, builtins as py};

fn has_mask(batch: PyObject) -> bool {
  "attention_mask" in batch && "error" not in batch
}

fn main() {
  let batch = py::dict(attention_mask: [1, 1, 0]);
  let stream = py::iter([4, 5, 6]);
  println(has_mask(batch), 5 in stream, int(py::next(stream)));
  println(4 not in [1, 2], 7 not in 1..7);
}
```

```text
true true 6
true true
```

A Goo collection is not a Python probe. For example, `[1, 2] in
batch` is rejected. Convert explicitly if needed, as in
`py::tuple([1, 2]) in batch`. An unhashable Python key can raise a
Python exception at run time.

## Rules

- Accept `key in source` when the source is a `PyObject`, including
  through an alias. Accept `PyObject` probes and the same Goo
  scalars as [Python arithmetic](0207-python-arithmetic.md). Preserve
  a Python probe's identity. Use the ordinary Python argument
  representation for a scalar, including `None`.
- Evaluate each operand once, left to right. An exit or exception
  skips the rest of the expression. Use CPython's containment
  operation on the two resulting objects. Honor special lookup
  of `__contains__`, truth testing of its result, iteration and
  sequence fallbacks, including consumption, identity shortcuts,
  exceptions, and reentrant callbacks. Return a Goo `bool`.
  A Python dictionary tests its keys. Ordinary Goo indexing,
  iteration and equality rules stay in force.
- Apply the same operation in the unshadowed built-in
  `contains(source, key)`, which evaluates the source first.
  Preserve lexical lookup. On a Python object, `source.contains(key)`
  continues to call the actual Python attribute.
- Support `key not in source` for all membership expressions,
  including static Goo collections on portable targets. Give it
  the precedence and left associativity of `in`. It means
  `!(key in source)`, including short circuiting of surrounding
  expressions. Keep `not` available as a name in all other positions.
  A bare block, `if`, `match` or `loop` ending with `}` can already
  end a statement before a variable named `not`. Preserve this
  boundary. Parenthesize such a left operand for negative membership.
- No change to `for x in items` syntax, comprehension sources, user
  methods, equality requirements for Goo collections or Python
  object iteration. A list of `PyObject` does not acquire structural
  equality. Python operations require a CPython host.

## Alternatives and costs

An explicit call to `operator.contains` remains possible. Calling
`source.__contains__(key)` directly misses iterator fallback,
can return a non-boolean object and uses ordinary attribute lookup.
Making `not` a keyword would break existing bindings. Limiting
its use to this operator keeps existing programs valid.

## Verification

Run the guide on bytecode and native CPython hosts. Compare against
Python on mappings, tensors, sequences, iterators and custom
classes with exceptional truth tests. Check both argument orders,
control flow, reentry and scope. Test static negative membership
on portable targets. Exercise trainer input and checkpoint checks,
including installed wheels. Test all supported Python versions.

## Open questions

Should Goo support additional Python predicates for identities and
missing values while preserving the existing union type test?

## Decision and evidence

Implemented in the [parser](../src/parser.rs) and
[checker](../src/check/python.rs). The CPython emitter uses
`CONTAINS_OP` and the native host uses `PySequence_Contains`.
A source expression that returns early now skips the operation.
The [Python client](../tests/fixtures/python_membership.py)
exercises real iteration, special lookup, exception handling,
evaluation order and reentrant callbacks on both hosts.
[Tensor checks](../tests/fixtures/python_membership_tensors.py)
also verified NumPy, PyTorch, gradient history and ambiguous truth.

Both verification builds passed 4,791 checks each across CPython
3.12.11, 3.13.13 and 3.14.10. All 1,049 native conformance cases
passed, including [negative membership](../tests/conformance/collections.rs)
with a variable named `not`. Both new wheel installations and all
three rotary integration suites passed. The [epoch loop](../workloads/causal_epoch/src/optimizer.goo)
and related workloads use 33 direct membership expressions in
place of explicit calls through `operator`. The byte model checks
also covered generation, accumulation, validation selection,
low-rank adapters and standalone weights.
