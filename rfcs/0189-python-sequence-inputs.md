# RFC 0189 · Check typed Python sequence inputs

**Status** Implemented
**Opened** 2026-12-20
**Dictionary revision** [RFC 0199](0199-python-dictionaries.md) supersedes the outer-only check for dictionaries with string keys.
**Related work** [Extensions](0144-python-extensions.md), [Python defaults](0184-python-default-arguments.md), [tokenizer](0188-byte-pair-encoding.md)

## Problem

A bytecode module checks that `ids: [int]` receives a list. It can
still interpret `[True]` as the ID 1 and `[123.0]` as the ID 123.
The native extension checks each element and rejects these inputs.
Python code using the same Goo function can silently produce
different bytes. An invalid element might also escape detection when
a function uses only the sequence length or when a default runs first.

## Guide

Put the following code in `rows.goo` and compile with
`goo build rows.goo -t python -o rows.pyc`. The same client works
with `-t extension -o rows.so` in a separate directory on Linux.

```rust
pub fn sizes(batches: [(str, [int])]) -> [i32] {
  [ids.len() for (_, ids) in batches]
}

pub fn coordinates(row: (i32, int)) -> (i32, int) { row }
```

Run this from a matching interpreter.

```python
import rows

assert rows.sizes([("train", [3, 4]), ("test", [])]) == [2, 0]
assert rows.coordinates((2**32 + 1, 2**80)) == (1, 2**80)
try:
  rows.sizes([("test", [True])])
except TypeError:
  pass
else:
  raise AssertionError("expected an invalid token")
```

## Rules

- At an ordinary bytecode export check the exact built-in `list` for
  `[T]` and the exact built-in `tuple` of the declared length for a
  tuple parameter. Check each element in order, descending through
  nested lists and tuples. Type aliases use their resolved types.
  A tuple parameter discarded or unpacked by a pattern follows the
  same rules. Perform these checks after argument binding and before
  any default expressions or the body execute.
- Apply the bytecode host's existing scalar checks at each level.
  In particular `bool` and `int` are distinct. Wrap `i32` values to
  signed 32 bits. Preserve the full range for `int`. The value for
  unit or `None` is Python `None`. `PyObject` accepts arbitrary values.
  A wrong kind, subclass of the requested built-in, wrong arity or
  invalid element raises `TypeError`. Do not call user conversions,
  equality or iteration methods to validate an input.
- Preserve the original bytecode input objects when all fields are
  already in range. If a contained `i32` wraps, create new containers
  along the affected paths and keep unchanged siblings. Leave the
  caller's input untouched. Opacity and identity of `PyObject` fields
  do not change. Do not promise alias preservation between separate
  conversions that require new objects.
- Check previously checked outer kinds such as a dictionary, set or
  buffer even when nested in a sequence. Do not descend into arbitrary
  mappings, sets, records, unions, closures or tagged values. Continue
  to require the declared layouts from callers for those values.
- The native extension already checks typed sequences recursively,
  taking snapshots and using its own scalar input rules. Preserve
  those rules, including acceptance of integers as `float` arguments.
  The bytecode target continues to require a Python float.

## Alternatives and costs

Checking only a tokenizer's list would leave other modules with the
same gap. Eagerly rebuilding every container would lose references
held by existing bytecode clients. Traversal costs work proportional
to the number of checked fields, even if a function needs only one.
Use a shared checker for repeated types. For large existing Python
arrays, a `PyObject` and explicit metadata checks can avoid per-ID
validation and copying.

## Compatibility

Existing clients supplying correctly typed data keep their results.
Programs relying on invalid layouts or out-of-range `i32` entries
need to pass appropriate values or use `int`. This change applies
to host inputs. Keep direct Goo calls, callbacks, kernels, return
representations, the native ABI and Wasm unchanged.

## Verification

Check both Python targets on CPython 3.12 through 3.14. Exercise
nested collections, wrong types, Python subclasses with side
effects, tuple arity, large positive and negative integers, defaults
and mixed arguments. Check unchanged bytecode references and
immutable conversion of overflowing values. Run existing snapshot
and host tests and exercise the original tokenizer failure.

## Open questions

Further mapping checks and a shared numeric conversion policy for
both Python hosts are separate decisions.

## Decision and evidence

Implemented shared [sequence checkers](../src/python/inputs.rs)
in the bytecode generator. Leaf lists use a lazy identity check
over built-in types. In-range integers keep their original objects.
A wrapped `i32` changes only the containers along the affected path.

The [client](../tests/fixtures/python_sequences.py) and
[host checks](../tests/cli/python_sequences.rs) cover nested values,
300-field tuples, aliases, subclasses, defaults, identity and very
large integers on CPython 3.12 through 3.14. The existing snapshot
and sequence tests still pass. Both Python targets now reject
`[True]` and `[123.0]` as token IDs.
