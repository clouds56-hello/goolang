# RFC 0305 · Sharing Goo dictionaries with Python

**Status** Implemented
**Opened** 2026-12-24
**Related work** [Python imports](0141-python-imports.md), [dictionary checks](0199-python-dictionaries.md), [mapping reads](0285-python-mapping-reads.md)

## Problem

A Python optimizer can retain a dictionary, update it in place and
expect its caller to see the update. An ordinary mapping proxy fails
`isinstance(state, dict)`. Passing a new dictionary on each call loses
the edits. Passing an unchecked dictionary lets a string reach an
integer operation.

## Guide

Save this Python helper as `worker.py`.

```python
def step(state: dict[str, int]):
  assert isinstance(state, dict)
  state["steps"] += 1
```

Save the caller as `train.goo` in the same directory.

```rust
use python::worker;

fn main() {
  let state: dict<str, int> = {"steps": 0};
  worker::step(state);
  println(state["steps"]);
}
```

Run `PYTHONPATH=. goo run train.goo -t python` or use `-t native`
on a Python host. Both print `1`. Assigning `"one"` to `state["steps"]`
in the helper raises `TypeError`. Supply an integer instead.

## Rules

- Use a real subclass of Python's `dict` for a shared Goo dictionary.
  The inherited hash table stores the entries. All aliases observe
  Python mutations, including those made after the original call.
- In packages using Python, share dictionaries with any valid scalar
  key and a value that both hosts can check on the way back. Values
  can be scalars, Python references, byte arrays, lists, tuples,
  dictionaries, sets, frozen sets, ranges, memory views and supported
  unions. For a generic constructor, select the contract when the
  dictionary reaches Python with concrete types.
- Store a union's Python payload in the table. Rebuild its Goo tag
  on a typed read. For example, Python can replace `None` with `7`
  in a `dict<str, int?>`. A `dict<str, int | str>` can hold a count
  and a file name. A nullable dictionary also keeps its identity
  when present.
- Check keys and values on subscription assignment, `update`,
  `setdefault` insertion and `|=`. Use exact scalar checks, including
  the distinction between integers and booleans. Check the range of
  `i32`. A batch update may already have inserted earlier valid entries
  when it encounters an invalid one.
- A caller can deliberately invoke `dict.__setitem__` or a CPython
  dictionary API that bypasses the override. Check typed reads too,
  including reads through entry iteration. Reject an invalid item
  before exposing it to a Goo operation. An unused invalid item need
  not fail an unrelated lookup.
- Goo's functional updates still produce a new value. A Python reference
  to the old dictionary continues to name the old value.
- Serialize as a plain Python dictionary. For example, a PyTorch
  DataLoader worker sends its batch to a separate process. The
  receiver can reconstruct the entries without importing the worker's
  generated class. Pickle preserves repeated references and cycles
  within one message. The new table has ordinary Python write behavior.
- A plain Python dictionary entering Goo through a checked
  `dict<str, T>` boundary becomes a fresh, validated Goo dictionary.
  This includes ordinary exported parameters in packages using Python.
  A matching Goo dictionary from the same module can pass through
  unchanged. Continue taking snapshots of typed callback returns and
  dynamically boxed aggregates. A directly boxed dictionary stays live,
  including when its type is nullable.
- Lists, sets, frozen sets, byte arrays and memory views stored as
  Goo values use checked snapshots on insertion and on typed reads.
  Check set items as keys, including the exclusion of NaN. A range
  requires `i32` endpoints, step and length. A memory view requires
  one dimension and format `B`. Preserve its visible bytes in logical
  order and its read-only flag. Python can still edit a stored mutable
  object. A later Goo read checks its current contents. A field typed
  as a [live Python container](0306-live-python-containers.md) keeps
  its identity.
- Keep the portable dictionary implementation for standalone native
  and WebAssembly programs. A Python class is a runtime representation
  for sharing data on a Python host. It adds no inheritance syntax to
  Goo.

## Alternatives and costs

A second backing table can diverge from the table used by Python's base
methods. A copy loses shared identity. A proxy satisfies fewer Python
callers. Directly sharing a plain dictionary requires deferring every
error until a read. The subclass catches ordinary mistakes at the write.
A Python library that requires `type(state) is dict` can still reject a
subclass.

## Compatibility

This changes the behavior of Python libraries that mutate dictionaries
created in Goo. Previously bytecode could expose unchecked writes and
native calls could discard them. Use `dict(state)` for an independent
table. [RFC 0199](0199-python-dictionaries.md) previously allowed an
ordinary bytecode export to reuse an unchanged plain Python dictionary.
Packages using Python now build a checked Goo table on both hosts so
that forwarding that argument cannot expose unchecked writes.

## Verification

Run a shared helper through bytecode and the native host. Test identity,
updates, retained aliases, failed writes, bypasses, nested dictionaries,
normal Goo updates and garbage collection. Check the portable targets
independently.

## Open questions

Could a future optimizer eliminate redundant checks between calls into
Python while preserving checks after an escaping reference mutates?

## Decision and evidence

The design discussion prioritized compatibility with `isinstance` and
visible mutation. A local CPython 3.12–3.14 experiment demonstrated that
assignment overrides alone miss bulk updates and direct base writes.

The [bytecode emitter](../src/python/dictionaries.rs) generates the
methods once for each entry contract. The [native host](../src/native/python/dictionaries.rs)
loads the corresponding code object and holds a managed reference to
the dictionary. The [interoperability tests](../tests/cli/shared_dictionaries.rs)
exercise both hosts with the same [Python client](../tests/fixtures/shared_dictionaries.py),
including direct writes through `PyDict_SetItem` and retained callbacks.
On CPython 3.12–3.14 the tests also cover bidirectional nullable values,
mixed fields and a generic nested dictionary accessed through Python's
raw `values()` view. The same tests cover mutable and frozen sets,
out-of-range endpoints and lengths, and strided or released views.
The [worker test](../tests/fixtures/predictor_workers.py)
uses two spawned PyTorch workers to send batches to their parent.
