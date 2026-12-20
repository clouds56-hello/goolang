# RFC 0211 · Unpack Python iterables in bindings

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Destructuring](0015-destructuring.md), [parameter patterns](0132-parameter-patterns.md), [exhaustive bindings](0138-exhaustive-bindings.md), [Python iteration](0205-python-iteration.md)

## Problem

Data loaders, mapping entries and library functions often return
several values. Reading `batch[0]` and `batch[1]` assumes integer
indexing, ignores extra fields and cannot consume an iterator.
A fixed positional binding can name each value and check the number
of fields at the point where data enters the loop.

## Guide

Use a tuple binding when the expected width is fixed. Each leaf
is still a live Python object. This program uses only Python's
standard library.

```rust
use python::builtins as py;

fn main() {
  let data = py::dict(red: 2, blue: 5);
  let mut total = 0n;
  for (name, count) in data.items() {
    println(str(name), int(count));
    total += int(count);
  }
  let (left, right) = py::iter([4, 6]);
  println(total, int(left) + int(right));
}
```

```text
red 2
blue 5
7 10
```

In a PyTorch loop use `for (inputs, labels) in loader`. A loader
yielding three values raises a Python `ValueError` before the
optimizer sees the batch. Use `for batch in loader` to handle
variable-width batches explicitly.

## Rules

- In ordinary bindings, accept a nonempty fixed tuple pattern on a
  `PyObject`, including aliases. This covers `let`, `for`, comprehension
  generators, Goo function parameters and lambda parameters. Apply
  the same rule at a Python field inside a larger unconditional Goo
  pattern. Preserve existing ordering, mutability, scopes and checks
  for repeated names.
- Unpack each Python subject through synchronous iteration, once.
  Bind fields as `PyObject`, preserving identity, including `None`.
  Wildcards consume their fields. A whole-value alias retains the
  original Python object. Nested tuple patterns unpack fields from
  left to right after the outer width has been checked. A binding
  with only wildcards must still perform the unpack.
- For width `n`, obtain the next `n` values and check for exhaustion
  with at most one more request. Do not request a length or collect
  the entire iterable. Too few or too many values raise `ValueError`.
  A noniterable normally raises `TypeError`. Propagate other iteration
  exceptions, preserving their identity and Python context-manager
  behavior. Only exact cardinality continues into the binding body.
  A failing iterator can already have yielded values. No rollback of
  earlier iteration or Python side effects is promised.
- `(value,)` expects exactly one item. Keep `()` as Goo unit.
  Python unpacking does not supply a rest pattern, a list pattern or
  a type conversion. Explicitly iterate to collect variable-width
  input. Continue to use fixed Goo tuple rules for statically typed
  tuples, including tuples returned from a checked Python binding.
- Restrict this operation to unconditional bindings. Keep `match`,
  conditional bindings and alternatives from testing a Python
  iterable by consuming it. A Python width mismatch is an exception
  from an operation during binding. It cannot skip a failed row,
  select another arm or silently filter a comprehension.
- A parameter used by a later default must unpack once for the whole
  call. First evaluate and convert supplied arguments as usual. If an
  initializer needs a Python pattern, process parameters in order,
  filling each omitted expression from earlier bindings before
  binding that parameter. Share the original names, aliases and fields
  across all initializers and the body. Do not replay a generator.
  Keep the same rules for Goo and `#[python(defaults)]` calls.
- Python imports require a Python host as before. The implementation
  must preserve the lifetime of early fields across later calls,
  garbage collection and interpreter reentry.

## Alternatives and costs

Using a typed binding is useful when the Python function always
returns a known concrete tuple. Opaque iterables can also be
generators, or records with a dynamically chosen implementation.
Checking the width buffers up to the number of fields in the pattern
and consumes one extra item on oversized input. A rest binding could
accidentally exhaust an unbounded iterator.

## Compatibility

Only previously rejected Python patterns gain behavior. There is no
new syntax for existing Goo tuples or for ordinary Python iteration.
Direct PyTorch loader examples can now use exact pairs.

## Verification

Run the guide and both interpreter hosts on CPython 3.12 through
3.14. Cover singletons, nested and very wide tuples, all-wildcard
patterns, typed and inferred parameters, reentry, errors, lifetime,
early exits, name capture, unbounded sources and failed validation.
Compare real DataLoader updates, optimizer state and gradients in
fresh installs. Check portable programs and both compiler profiles.

## Open questions

Variable-width Python bindings and conditional matching over opaque
values need separate designs.

## Decision and evidence

Implemented [fixed Python bindings](../src/check/patterns.rs) with
one unpack operation per subject. The bytecode target uses
`UNPACK_SEQUENCE`. The native host buffers each requested field in
the GC root frame, then checks for exhaustion. A private entry for
[dependent defaults](../src/check/generated/defaults.rs) shares
the first binding across initializers and the body. Replaying the
original parameter in each initializer could consume it twice.

The [host checks](../tests/cli/python_unpack.rs) pass through CPython
3.12 to 3.14, including 257 fields, nested errors, unbounded sources,
callbacks, reentry and collection. In both kinds of installed wheel
the [DataLoader example](../workloads/learn_records/src/main.goo)
matched all twelve [independent PyTorch updates](../tests/loader_iteration.py).
Wrong batch widths failed before an update. Both compiler profiles,
native conformance and the example comparison passed.

[RFC 0235](0235-python-rest-bindings.md) later added rest bindings
for finite Python iterables while retaining these exact-width rules.
