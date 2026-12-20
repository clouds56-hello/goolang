# RFC 0213 · Expand arguments in Python calls

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Tuple arguments](0125-tuple-arguments.md), [Python keyword arguments](0183-python-keyword-arguments.md), [Python iteration](0205-python-iteration.md), [Python bindings](0211-python-unpacking.md)

## Problem

A Python data pipeline can supply a batch as a sequence and loader
options as a mapping. Moving its caller to Goo currently requires
knowing every position and option name at compile time. A wrapper
that selects the optimizer, loader or model dynamically should be
able to pass the same configuration to Python.

## Guide

For a dynamic Python call, write `*values` to add positional
arguments from an iterable. Use `**options` to add keywords from a
mapping. Ordinary Goo labels still use `:`.

```rust
use python::builtins as py;

fn main() {
  let values = py::iter([3, 5]);
  let options = py::dict(sep: "/", end: "!\n");
  py::print(2, *values, 7, **options);
  let row = py::dict(**{"source": "train"}, count: 4);
  py::print(row["source"], row["count"]);
}
```

```text
2/3/5/7!
train 4
```

With an imported PyTorch `DataLoader`, a wrapper can call
`DataLoader(records, collate_fn: collate, **options)` and accept the
caller's choices for batch size and shuffling. An option named
`collate_fn` raises a duplicate keyword error.

## Rules

- Restrict dynamic expansion to calls that resolve to Python.
  Support qualified imports, Python members and Python callable
  values in scope. Resolve lexical names and receiver priority as
  before. Expansion does not search for a function on an unknown
  first element.
- Positional arguments and `*` expansions come first. Ordinary
  named arguments and `**` expansions can follow in any order.
  Multiple expansions and a trailing comma are allowed. Reject
  missing operands, positional arguments after any keyword,
  duplicate explicit labels and expansion on Goo declarations,
  typed bindings, macros or constructors.
- Evaluate the callable once, then evaluate arguments in written
  order, including receivers and keys. Fully expand each source
  before evaluating the next operand. Take each ordinary operand
  once. Use the same Python conversion as for an ordinary argument.
  Allow a Python object or a convertible Goo iterable for `*`.
  Allow a Python object or a Goo dictionary with `str` keys for `**`.
  Reach the callee only after all expansion has succeeded. A failure
  or an early exit prevents later argument evaluation. The final
  Python argument checks still belong to the call itself.
- Iterate each positional expansion to exhaustion. Require a mapping
  for keyword expansion. Lists of pairs do not qualify. Preserve
  keyword order from the mapping and positional order from the
  iterable. Python decides the order supplied by an opaque object.
  A repeated keyword across sources, a non-string keyword or an
  incompatible dynamic source raises Python `TypeError`. Do not
  silently replace an earlier value. Follow CPython's exception
  rules for expansion. While merging a mapping, an `AttributeError`
  or single-argument `KeyError` becomes a `TypeError`, including when
  raised by `keys` or item lookup. Propagate other user exceptions
  and preserve the usual behavior of `with` on both hosts.
- Keep Python objects alive during subsequent expansion and Python
  reentry. Pass through live Python objects, including tensors with
  gradients, without copying their data. Do not modify the argument
  sources on the caller's behalf. Iteration may consume a generator.
  A single ordinary argument still passes one object intact.
- Keep `...point` as Goo's existing static tuple expansion. It can
  participate in overload selection and contextual typing. It can
  still appear alongside Python expansions in a Python call.
  The new forms do not define variadic Goo parameters or change
  ordinary multiplication and exponentiation.

## Alternatives and costs

Reusing `...` for a dynamic iterable would make the width of a
spread unknown during Goo overload selection. Distinct syntax keeps
static tuple checking and makes the Python boundary explicit.
The dynamic path collects positional arguments and a keyword
dictionary before invoking the callable. It can exhaust memory on
an unbounded source. Avoid passing an unbounded iterator after `*`.

## Compatibility

Existing calls and portable programs retain their current behavior.
The new syntax requires a Python host. A call such as `sum(*rows)`
to a Goo function is rejected even when `rows` has one item.

## Verification

Run both hosts on CPython 3.12 through 3.14. Test the guide and
mixed calls, mappings, order, collisions, failure paths, lexical
scope, macros, defaults, reentry, cleanup and non-Python diagnostics.
Compare an actual configured PyTorch workflow and fresh installations.
Check existing program output and both compiler profiles.

## Open questions

Variadic Goo declarations and capturing an arbitrary Python call
signature on export would require separate designs.

## Decision and evidence

Implemented ordered expansion for dynamic Python calls in
[the checker](../src/check/python.rs), [CPython bytecode](../src/python/emit.rs)
and [native hosting](../src/native/python.c). Ordinary calls retain
their existing path. A [cross-host client](../tests/fixtures/python_expansion.py)
checks source order, identity, errors during lookup, CPython's
keyword error translation and cleanup on Python 3.12 through 3.14.
[Compiler tests](../tests/cli/python_expansion.rs) cover static
restrictions and wide argument lists.

Both kinds of installed wheel ran the [Goo loader](../workloads/learn_records/src/main.goo)
with Python-supplied batching options. Its [training comparison](../tests/loader_iteration.py)
matched gradients, parameters and optimizer state after each step.
Both compiler profiles, native conformance and the example
comparison passed.
