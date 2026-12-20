# RFC 0219 · Python keyword arguments for Goo callbacks

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Goo callbacks](0167-python-callbacks.md), [Python keyword arguments](0183-python-keyword-arguments.md), [typed callback results](0196-python-batch-callbacks.md), [training epochs](0218-python-training-epoch.md)

## Problem

A Python library often calls a function with keywords. For example,
a model may receive `model(**batch)` with `input_ids` and
`attention_mask`. Passing a positional-only closure fails before
the first tensor operation. The library should be able to retain
a Goo function that advertises selected names and captures state.

## Guide

Wrap an explicitly typed lambda with `PyObject::named_callback`.
Callers may pass its inputs positionally, by keyword or both.

```rust
use python::{PyObject, operator};

fn make_score(offset: i32) -> PyObject {
  PyObject::named_callback((value: i32, scale: i32) => value * scale + offset)
}

fn main() {
  let score = make_score(3);
  println(i32(score(scale: 5, value: 7)), i32(score(2, scale: 4)));
  println(i32(operator::call(score, 6, 3)));
}
```

```text
38 11
21
```

In a Python client calling `score(7, value=2)` raises `TypeError`.
The first positional argument already supplied `value`. Keep
`PyObject::callback` for a positional-only interface.

## Rules

- Add `PyObject::named_callback(f)` as a Python-host operation
  returning a `PyObject`. Accept an inline typed lambda, an
  unambiguous direct Goo function reference, or a direct bound
  method with a concrete signature. Resolve lexical names and
  type aliases as in ordinary function values. Capture the
  receiver and other values once, at registration.
- A stored or returned function value carries a function type
  without labels. Reject it as the argument to this operation.
  To assign stable names, pass a typed lambda that calls the
  stored function. Use the same approach for overloaded or
  generic targets that need extra context.
- Use the [public Python parameter rules](0183-python-keyword-arguments.md).
  A binding of an entire argument supplies its name. A pattern
  such as `pair @ (x, y)` names the whole pair. An unnamed
  parameter and all parameters before it stay positional-only.
  Hide a bound receiver and all captured values. Keep every
  argument required, even if the original declaration supplies
  a Goo default. Python export attributes on the original
  declaration apply only at that declaration's export.
- Bind inputs before running Goo code. Accept positional values
  followed by keywords in any order. Reject missing, excessive,
  duplicate, unknown or positional-only keyword arguments with
  Python `TypeError`. Keep the label set local to that callback.
  Two functions with the same types may have different names.
  Preserve Python's evaluation order for supplied arguments.
- Apply the same checked parameter conversions, result types,
  `Result` error handling, reentry, exception identity and
  capture lifetimes as `PyObject::callback`. An argument or body
  failure leaves the callable usable. Returning the callable
  from a library must keep its captures reachable and allow the
  Python garbage collector to collect unreachable cycles.
- The bytecode implementation can expose names on the callback
  adapter while keeping the closure positional-only. The native
  implementation can share the keyword binder used by public
  functions and enter the existing callback guard. Keep normal
  positional calls free of keyword dictionary construction.

## Alternatives and costs

Changing the original callback operation would silently expose
implementation names in existing programs. Accepting a second
list of strings at runtime would duplicate the names and delay
mistakes until registration. Requiring a visible declaration
keeps names predictable with one extra wrapper at dynamic sites.
A native call by keyword needs storage for ordered arguments.

## Compatibility

The positional operation, Goo function types, existing named calls
and exported defaults stay unchanged. Python imports still require
a matching Python host. A standalone native binary that imports
Python also needs the binder. This change does not add variadic
Goo declarations or keyword-only arguments.

## Verification

Run the example and callback clients on both hosts and CPython
3.12 through 3.14. Exercise positional and keyword calls, named
patterns, bound receivers, lexical resolution, label collisions,
misuse of stored values, checked conversions, exceptions, reentry
and capture release. Install both wheel types and call a Goo
forward function from a Python model with a keyword batch. Compare
predictions and gradients with PyTorch. Run conformance tests.

## Open questions

Should a later interface expose opt-in defaults, and how would
a caller distinguish omission from a supplied Python value?

## Decision and evidence

Implemented `PyObject::named_callback` for both Python hosts.
The [client tests](../tests/fixtures/python_keyword_callbacks.py)
passed on CPython 3.12, 3.13 and 3.14, including signatures,
checked conversions, reentry and cyclic collection. The compiler
[checks](../tests/cli/python_keyword_callbacks.rs) cover direct
references in reordered modules and reject lost labels.

The [Goo forward method](../tests/fixtures/keyword_model/src/model.goo)
and [epoch loop](../workloads/causal_epoch/README.md) worked together
as two installed wheels on each host. The [training client](../tests/fixtures/keyword_forward.py)
matched PyTorch on logits, gradients, weights and AdamW state for
three updates. The existing positional callback remains unchanged.

[RFC 0238](0238-python-callback-defaults.md) adds explicit optional
parameters at callback registration.
