# RFC 0279 · Accept optional Python callbacks on Goo exports

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Checked callbacks](0278-python-callable-parameters.md), [Default arguments](0184-python-default-arguments.md), [Python unions](0263-python-union-types.md)

## Problem

A training loop can run with or without a progress reporter. With
a parameter of type `Report | None` the caller can omit a default
on bytecode, but supplying `None` or a function causes a subscript
error. An extension rejects the type. A dynamic parameter requires
another check in the body and hides the signature from Goo callers.

## Guide

Save this as `counts.goo`. The reporter observes running token
counts. Its Python result is discarded.

```rust
type Report = (str, int) => ();

#[python(defaults)]
pub fn count(rows: [int], report: Report | None = None) -> int {
  let mut total = 0n;
  for tokens in rows {
    total += tokens;
    if report is not None { report("train", total); }
  }
  total
}
```

Build `goo build counts.goo -t python -o counts.pyc`. Run the
following with a matching CPython in that directory. To test the
extension, build `counts.so` in a second directory with `-t extension`.

```python
import counts

seen = []
rows = [2, 5, 7]
assert counts.count(rows) == counts.count(rows, None) == 14
assert counts.count(rows, report=lambda name, n: seen.append((name, n))) == 14
assert seen == [("train", 2), ("train", 7), ("train", 14)]
```

Calling `report("train", total)` without narrowing the union is
a Goo type error. In Python, `counts.count([], False)` raises
`TypeError` even when there are no rows.

## Rules

- At a Python entry point, recognize a direct parameter whose
  normalized union has precisely one supported function type and
  `None`. Use its actual Goo tags. Aliases and the order of the
  arms have no effect.
- Convert explicit `None` to the absence arm. Convert a supplied
  function using the [ordinary callable rules](0278-python-callable-parameters.md).
  Check every supplied argument before running a default or the
  function body. Preserve the original Python exception and check
  successful results when the callback runs.
- An optional type by itself does not permit omission. With
  `#[python(defaults)]`, omission or `...` evaluates that parameter's
  default once. Explicit `None` skips the initializer, including when
  it would have supplied a function.
- Keep ordinary Goo calls, narrowing and captures intact. Bytecode
  can take back the module's opaque Goo closures. A nullable
  closure crosses the boundary as that same closure or `None`.
  Reject tagged pairs without consulting a caller's equality operator.
- Leave Python results and general checked-value conversions alone.
  There is no automatic conversion inside a container, for another
  union such as `Report | str` or for two different function types.
  Extensions continue to reject unsupported signatures. Standalone
  native and Wasm calls use ordinary Goo values.

## Alternatives and costs

A no-op function default would call Python or Goo for every item
even in a run with reporting disabled. A `PyObject` parameter keeps
validation under the body's control, which is useful when workers
need to agree on setup failures. For a local callback an explicit
union makes the disabled case visible. Each supplied function costs
one closure and the union carries a tag.

## Compatibility

Existing Python callers can keep passing a function or `None`.
Callers relying on an exception from indexing these objects will
see the intended behavior instead. A Goo caller migrating from
`PyObject` uses a typed function or narrows a dynamic value first.
A distributed loop can keep validating hooks during coordinated
setup to avoid leaving peers waiting at the first collective.

## Verification

Run the guide on both Python hosts and call it from portable Goo.
Cover required arguments, omission, explicit absence, defaults
with observable effects, invalid values, captured functions, checked
results, reentry and bytecode round trips. Read live PyTorch gradients
with and without a reporter. Check shared weights, frozen weights,
absent gradients, replacement, clearing and Python exception identity.

## Open questions

Automatically exposing returned function values to Python and
reading callable annotations from Python metadata remain separate
decisions.

## Decision and evidence

Implemented. The [shared parameter rule](../src/ir/callables.rs)
recognizes just one function and `None`. Both the
[extension](../src/native/extension.rs) and
[bytecode](../src/python/inputs/callables.rs) reuse the ordinary
callable converter. A closure made with an explicit `# RFC 0279 · Accept optional Python callbacks on Goo exports

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Checked callbacks](0278-python-callable-parameters.md), [Default arguments](0184-python-default-arguments.md), [Python unions](0263-python-union-types.md)

## Problem

A training loop can run with or without a progress reporter. With
a parameter of type `Report | None` the caller can omit a default
on bytecode, but supplying `None` or a function causes a subscript
error. An extension rejects the type. A dynamic parameter requires
another check in the body and hides the signature from Goo callers.

## Guide

Save this as `counts.goo`. The reporter observes running token
counts. Its Python result is discarded.

```rust
type Report = (str, int) => ();

#[python(defaults)]
pub fn count(rows: [int], report: Report | None = None) -> int {
  let mut total = 0n;
  for tokens in rows {
    total += tokens;
    if report is not None { report("train", total); }
  }
  total
}
```

Build `goo build counts.goo -t python -o counts.pyc`. Run the
following with a matching CPython in that directory. To test the
extension, build `counts.so` in a second directory with `-t extension`.

```python
import counts

seen = []
rows = [2, 5, 7]
assert counts.count(rows) == counts.count(rows, None) == 14
assert counts.count(rows, report=lambda name, n: seen.append((name, n))) == 14
assert seen == [("train", 2), ("train", 7), ("train", 14)]
```

Calling `report("train", total)` without narrowing the union is
a Goo type error. In Python, `counts.count([], False)` raises
`TypeError` even when there are no rows.

## Rules

- At a Python entry point, recognize a direct parameter whose
  normalized union has precisely one supported function type and
  `None`. Use its actual Goo tags. Aliases and the order of the
  arms have no effect.
- Convert explicit `None` to the absence arm. Convert a supplied
  function using the [ordinary callable rules](0278-python-callable-parameters.md).
  Check every supplied argument before running a default or the
  function body. Preserve the original Python exception and check
  successful results when the callback runs.
- An optional type by itself does not permit omission. With
  `#[python(defaults)]`, omission or `...` evaluates that parameter's
  default once. Explicit `None` skips the initializer, including when
  it would have supplied a function.
- Keep ordinary Goo calls, narrowing and captures intact. Bytecode
  can take back the module's opaque Goo closures. A nullable
  closure crosses the boundary as that same closure or `None`.
  Reject tagged pairs without consulting a caller's equality operator.
- Leave Python results and general checked-value conversions alone.
  There is no automatic conversion inside a container, for another
  union such as `Report | str` or for two different function types.
  Extensions continue to reject unsupported signatures. Standalone
  native and Wasm calls use ordinary Goo values.

## Alternatives and costs

A no-op function default would call Python or Goo for every item
even in a run with reporting disabled. A `PyObject` parameter keeps
validation under the body's control, which is useful when workers
need to agree on setup failures. For a local callback an explicit
union makes the disabled case visible. Each supplied function costs
one closure and the union carries a tag.

## Compatibility

Existing Python callers can keep passing a function or `None`.
Callers relying on an exception from indexing these objects will
see the intended behavior instead. A Goo caller migrating from
`PyObject` uses a typed function or narrows a dynamic value first.
A distributed loop can keep validating hooks during coordinated
setup to avoid leaving peers waiting at the first collective.

## Verification

Run the guide on both Python hosts and call it from portable Goo.
Cover required arguments, omission, explicit absence, defaults
with observable effects, invalid values, captured functions, checked
results, reentry and bytecode round trips. Read live PyTorch gradients
with and without a reporter. Check shared weights, frozen weights,
absent gradients, replacement, clearing and Python exception identity.

## Open questions

Automatically exposing returned function values to Python and
reading callable annotations from Python metadata remain separate
decisions.

## Decision and evidence

Implemented. The [shared parameter rule](../src/ir/callables.rs)
recognizes just one function and `None`. Both the
[extension](../src/native/extension.rs) and
[bytecode](../src/python/inputs/callables.rs) reuse the ordinary
callable converter.  ascription can
also come back through a parameter. Reusing the linked adapter
keeps the capture check consistent.

[Guide and round-trip tests](../tests/cli/python_callable.rs)
cover portable calls, narrowing and malformed captures. The
[Python fixture](../tests/fixtures/callable_inputs.py) checks
default effects, lifetime, exceptions and reentry. The
[gradient example](../docs/python.md#read-a-live-tensor-gradient)
and [PyTorch comparison](../tests/fixtures/torch_gradients.py)
verify that the next gradient can change while a callback runs.
Both Python targets passed in fresh wheel installs.
