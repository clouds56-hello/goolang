# RFC 0271 · Read Python TypedDict fields by name

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Source discovery](0259-python-type-sources.md), [Union checks](0263-python-union-types.md), [Item reads](0269-python-item-reads.md), [Iterator items](0270-python-iterator-items.md)

## Problem

One PyTorch batch may contain a tensor of token IDs, the source
file name and an optional label. A single `getitem` result for all
string keys loses that distinction. A Python producer can already
describe the types in a `TypedDict`. Checking a returned dictionary
against the declaration as a Python class can itself raise `TypeError`.

## Guide

Put this producer in `batches.py` beside `main.goo`.

```python
from typing import NotRequired, TypedDict


class Batch(TypedDict):
  source: str
  tokens: int
  label: NotRequired[str]


def read() -> Batch:
  return {"source": "train", "tokens": 31}
```

Use a string literal to select a field. Guard a key that can be absent.

```rust
use python::batches;

fn main() {
  let batch = batches::read();
  println(batch["source"].upper(), batch["tokens"] + 1n);
  if "label" in batch {
    println(batch["label"].upper());
  }
}
```

Run `PYTHONPATH=. goo run main.goo -t python` or use `-t native`.

```text
TRAIN 32
```

`let count: int = batch["source"];` fails during checking. Use
`batch["tokens"]` for the count. Reading `batch["label"]` without
the guard would raise Python's `KeyError` for this input.

## Rules

- Use the package's existing Python search paths. Recognize
  `typing.TypedDict` and `typing_extensions.TypedDict` through
  imports and aliases in stubs and annotated modules. Accept
  non-generic class declarations, including simple inheritance,
  and the functional form with a matching literal name and a
  literal dictionary of string keys. Allow a Boolean `total`.
  Resolve each annotation in its declaring module. Do not execute
  the producer or the annotation during checking.
- Retain the declaration name through Python signatures, constructor
  results, Goo imports, type aliases, iterators, attributes, checked
  expressions and callbacks. Re-exports of a declaration denote the
  same dictionary type. At runtime check for an instance of
  `builtins.dict`. Keep the original reference and accept dictionary
  subclasses. Never enumerate keys, test for required fields or
  read a value on entry. Let Python bind constructor arguments.
- Use a direct string literal in a single subscript to find a key.
  Apply the file's explicit `#[pyi]` subscript signature on the
  runtime dictionary class first. For discovery use the reading
  package's type sources as in RFC 0259. A field inherited through
  two paths from the same declaration has a single origin. Multiple
  declarations of a key, an unresolved hierarchy, an unknown key or
  a key computed at runtime supplies no field type. Keep such reads
  dynamic. A field does not define an attribute or method.
- `Required[T]`, `NotRequired[T]` and `total=False` describe presence.
  A successful read still gives `T`. `T | None` allows an actual
  `None` value. Keep live field types including nested typed
  dictionaries. Leave unsupported annotations and values requiring
  a mutable snapshot as `PyObject`. A recursive reference needs no
  expansion until a caller asks for the next field.
- Evaluate the receiver and key once. Use ordinary Python subscription
  and check only the returned value. Preserve `__missing__`, changes
  through aliases and Python exceptions. A stale type raises
  `TypeError` at that read. Writes, membership, iteration, slices
  and dictionary methods keep their own Python semantics.
- A typed dictionary can widen to the Python dictionary class or
  `PyObject`. Accept declared subclasses for Python parameters.
  Keep distinct declarations separate in Goo. A dynamic object can
  be checked with `$Batch`. A checked Python union cannot distinguish
  two dictionary declarations, another instance of the same runtime
  class or a Goo dictionary snapshot from this dictionary by its keys.
  Allow distinct alternatives such as `Batch | None`.

## Alternatives and costs

A Goo record would require copying each field or writing a wrapper.
A homogeneous mapping view works when every key has the same value
type. Reading the existing Python declaration adds bounded source
lookups. A boundary check cannot guarantee that a later read will
succeed. Eager validation would call user code for unused keys and
still miss changes made after the check.

## Compatibility

An existing read may now select a more specific overload or expose
an incorrect annotation. Use `PyObject` for a dynamic receiver.
A direct Python import still requires its value at runtime. Use
`batches::Batch` through the module import for a type that exists
only in a stub. Bytecode and native extensions use the same Python
objects and exceptions. Wasm still rejects Python imports.

## Verification

Run the guide on both hosts. Test aliases, inheritance, quoted and
functional declarations, nested and optional values, diagnostics,
dynamic fallback, package isolation, custom dictionary behavior,
identity, mutation, missing keys and validation without Python.
Exercise the result with a mixed batch from a PyTorch DataLoader.

## Open questions

Inference for `get`, literal types stored in variables, structural
subtyping, generic declarations and static checks on writes are
separate decisions.

## Decision and evidence

Implemented after local review and Codex self-review. The first
run of the guide failed when the old compiler asked Python to check
an instance against `Batch`. Using the dictionary class for that
check keeps stub-only declarations usable and leaves lookup under
Python's control. The [source reader](../src/resolve/pyi/reader/typed_dicts.rs)
binds the marker where the declaration appears, so rebinding its
name later leaves earlier dictionaries intact. The [resolver](../src/resolve/pyi/sources/typed_dicts.rs)
follows inherited fields with a bounded search and resolves recursive
annotations one key at a time.

[Compiler tests](../tests/cli/python_typed_dicts.rs) cover the guide,
aliases, stubs, local signatures, package paths, overloads, ambiguity
and rejection cases. The [Python client](../tests/fixtures/typed_dicts.py)
checks live dictionary subclasses, unchanged exceptions, identity,
callbacks and missing keys. The [PyTorch example](../docs/python.md#read-a-python-typeddict)
exercises `FlexKernelOptions` directly from its installed declaration
on bytecode and native hosts.
