# RFC 0290 · Read a typed Python sequence in place

**Status** Proposed
**Opened** 2026-12-21
**Related work** [Python sequence inputs](0189-python-sequence-inputs.md), [Item reads](0269-python-item-reads.md), [Iterable items](0273-python-iterable-items.md), [Mapping reads](0285-python-mapping-reads.md), [Python stub output](0288-python-stub-output.md)

## Problem

A dataset can return a Python `Sequence[Tensor]` with an expensive
`__getitem__`. To compare the first and last items, a Goo caller needs
two reads. A Goo `[Tensor]` input expects a list and checks the entire
list. A `PyObject` input keeps the original object and requires an
explicit check on each read. Python already declared the item type.

## Guide

Save this as `batches.py`.

```python
from collections.abc import Sequence


class Batch(Sequence[int]):
  def __len__(self):
    return 1_000_000

  def __getitem__(self, index):
    if index == 0:
      return 2
    if index == -1:
      return 7
    raise AssertionError("unexpected row")


def load() -> Sequence[int]:
  return Batch()
```

Save this as `main.goo` in the same directory.

```rust
use python::batches;
use python::collections::abc::Sequence;

pub fn ends(rows: Sequence<int>) -> int {
  rows[0] + rows[-1]
}

fn main() {
  let rows = batches::load();
  println(ends(rows), rows[-1] - rows[0]);
}
```

Run `PYTHONPATH=. goo run main.goo -t python` or use `-t native`.

```text
9 5
```

The custom sequence controls how each negative index is handled.
`rows["first"]` fails at compile time because a sequence needs an
integer index. A missing index raises the original Python exception.

## Rules

- Recognize [`collections.abc.Sequence`](https://docs.python.org/3.14/library/collections.abc.html#collections.abc.Sequence)
  and its [`typing.Sequence` alias](https://docs.python.org/3.14/library/typing.html#typing.Sequence)
  through ordinary imports and type sources. A checked boundary tests
  the ABC. It must preserve identity without fetching the length,
  requesting an iterator, reading an item or copying the sequence.
- A declared item follows the [live item rules](0273-python-iterable-items.md#rules).
  Python `Any` and explicit Goo `PyObject` describe dynamic items.
  Unsupported Python annotations stay dynamic. Reject explicit types
  requiring mutable snapshots and ambiguous checked unions. Emit the
  corresponding `Sequence[T]` in generated stubs.
- For integer indices, call the object's subscription operation once
  and check its result. Evaluate receiver and key in order. A second
  read observes alias mutation. Slices, dynamic Python keys, writes
  and additional methods retain their existing Python behavior.
  Explicit `#[pyi]` declarations take priority.
- Iteration checks items as they are consumed. Widen a sequence to an
  `Iterable` of the same item type. An iterable by itself cannot promise
  indexing. Let Python handle the creation and advancement of cursors.
- A Python function annotated to accept a sequence can consume a
  compatible Goo list, tuple or other supported sequence through its
  usual conversion. Check known types when selecting overloads.
  Never consume items to choose a signature. An explicit Goo
  `Sequence<T>` parameter describes a Python reference.
- Apply the same rules on both Python hosts. Standalone Wasm still
  rejects Python imports.

## Alternatives and costs

An explicit interface for each loader can describe richer indexing.
It repeats the declaration when callers already know the sequence's
item type. Using `Iterable` alone would also admit one-shot cursors.
An ABC check excludes a class that only happens to define similar
methods. Dynamic code and a local interface remain available.

Checking an item on each read can cost more when a program repeatedly
traverses the entire list. A bad item can fail late. A Python library
receiving the original sequence can still choose to copy it.

## Compatibility

Keep Goo `[T]` snapshots and Python `list[T]` result conversion
unchanged. A newly understood sequence annotation can reveal a
mismatch in an argument or result that previously stayed dynamic.
Unparameterized classes keep their current meaning.

## Verification

Run the guide on both targets. Use an observable lazy sequence and
a list with an unread invalid item. Test alias mutation, slices,
exceptions, iteration, typed arguments, type aliases, overloads,
explicit interfaces, generated stubs and CPU PyTorch gradients.
Compare with the existing list conversion.

## Open questions

Mutable sequence contracts, typed slices and negative index
normalization inside Goo are outside this proposal.

## Decision and evidence

In the initial probe `rows[0] + rows[-1]` from a `Sequence[int]`
result had type `PyObject`. On both targets an explicit `[int]` input
rejected the custom sequence and a list containing an invalid middle
element. A dynamic receiver with two postfix checks read only the two
requested indices.
