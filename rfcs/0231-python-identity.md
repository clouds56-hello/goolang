# RFC 0231 · Python identity and negated type tests

**Status** Implemented
**Opened** 2026-12-20
**Related work** [union dispatch](0007-union-dispatch.md), [rich comparisons](0217-python-comparisons.md), [membership](0230-python-membership.md)

## Problem

A trainer often tests whether a gradient is missing, two weights
are tied, or a tensor has a particular dtype. Equality can invoke
arbitrary Python code and can return a tensor. The current spelling
`bool(operator::is_(grad, None))` requires an import and an explicit
conversion. Goo already uses `is` to check a union member type.
Keep that syntax and its narrowing rules.

## Guide

```rust
use python::{PyObject, builtins as py};

fn inspect(value: PyObject, other: PyObject) {
  println(value is other, value is not None, py::type(value) is py::list);
}

fn count(value: i32 | None) -> i32 {
  if value is not None { value + 1 } else { 0 }
}

fn main() {
  let first = py::list([1, 2]);
  let copy = py::list(first);
  inspect(first, first);
  inspect(first, copy);
  println(count(7), count(None));
}
```

```text
true true true
false true true
8 0
```

Bind a computed reference before using it on the right. For example,
`let output = model["head"].weight;` lets a trainer check
`model["tokens"].weight is output`. A check of `value is 1` is
invalid. Use equality to test a number. A Python `1` and `True`
compare equal but only `True` passes `value is true`.

## Rules

- Keep `is` at equality precedence. Select its meaning using the
  static type of the left expression. For a `PyObject`, including
  an alias, compare Python identity and return a Goo `bool`.
  Evaluate the left expression once before reading the reference
  on the right. Preserve exceptions, context cleanup and short
  circuiting. Do not call equality, ordering or truth hooks.
- On the right, accept `None`, `true` and `false` (also `True` and
  `False`), or a name resolving to a `PyObject`, `None` or `bool`.
  A name can be qualified, as in `torch::float64`. Use normal
  lexical lookup, including captures, block imports and shadowing.
  Reject other scalars and collections. Do not box a fresh Goo
  value and compare its address. Use the Python singleton for each
  Boolean value and for `None`.
- Keep the existing right-hand type grammar and postfix binding.
  A following call, subscript or dot applies to the test result.
  A complex reference on the right therefore needs a local name.
  A Python class on the right is an object like any other. Use
  `py::isinstance` for an instance check.
- With a union on the left, test a member type as before. Keep
  narrowing of immutable locals on success, on failure, in chains
  and after a branch exits. A union containing `PyObject` tests
  the union tag first. Testing its extracted Python member can
  then compare identity.
- Add `is not` for both meanings. It negates the test. For a union
  swap the successful and unsuccessful refinements, including
  in multi-member unions. A failed chain retains the original
  type. Use `not` contextually when followed by a test target.
  Keep `not` usable as an ordinary name and a type name.
- Keep other left operand types invalid. Keep Python identity on
  CPython hosts. Both positive and negative union tests work on
  all targets.

## Alternatives and costs

An additional symbolic operator would allow arbitrary operands but
would add a second spelling of reference tests. Restricting the
right side avoids assigning a different meaning to postfix calls
on existing type tests. The explicit Python `operator.is_` remains
available for two complex operands. Comparing the Goo handles
themselves would fail when two distinct handles refer to the same
underlying Python object.

## Compatibility

Existing type tests retain their parsing and behavior. The word
`not` remains legal as a binding. A type called `not` is still
available in `if value is not { ... }`. Python identity becomes
available where checking previously rejected the left operand.

## Verification

Run the guide on both hosts with CPython 3.12 through 3.14. Compare
singletons, mutable aliases, repeated retrievals and distinct but
equal objects against Python. Exercise raising hooks, reentry,
callbacks and real tensor parameters. Test negative union narrowing
on bytecode, Wasm and native Linux with shadowing, condition chains
and early exits. Rebuild the training packages, integrated tests
and installed wheels.

## Open questions

Could a general right expression coexist with postfix calls on
a type test without ambiguity?

## Decision and evidence

Implemented. Keep postfix binding and resolve a named reference
with the normal lexical rules. The bytecode emitter uses CPython's
`IS_OP` and the native host compares the Python objects held by
the handles. The [Python clients](../tests/cli/python_identity.rs)
check identity without calling equality or truth tests, including
Python callbacks, failures, captures and repeated retrievals.
The [tensor client](../tests/fixtures/python_identity_tensors.py)
distinguishes shared weights from a view that shares storage.
The [union tests](../tests/conformance/condition_chains.rs)
cover negation, tag remapping, aliases, continuations and shadowing.

Debug and release verification passed on CPython 3.12, 3.13 and
3.14 with 4,812 checks in each configuration. The additional
release native run passed 1,064 checks. All 550 rebuilt binaries
matched across profiles. The tensor package, 25 byte model suites,
three rotary suites and both training wheel formats passed.
On a local CUDA device, strict FP32 runs matched through 67 updates
on both hosts, including restarts after 23 and 35 updates.
[The next RFC](0232-short-circuit-narrowing.md) addresses
compound Boolean guards on Goo unions.

[RFC 0242](0242-python-identity-expressions.md) adds computed
right operands in parentheses.
