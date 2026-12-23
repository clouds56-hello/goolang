# RFC 0265 · Declare Python attribute reads in `#[pyi]`

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Call signatures](0257-python-call-signatures.md), [Attribute reads](0261-python-attribute-reads.md), [Python unions](0263-python-union-types.md)

## Problem

A library can register a layer or parameter dynamically. The layer
may also be installed without annotations. A project that knows the
type of `layer.weight` should be able to declare it alongside
`forward` and invocation, then read the current parameter on demand.

## Guide

Run this program with the Python standard library.

```rust
use python::pathlib::Path;

#[pyi]
impl Path {
  parent: Self;
  name: str;
}

fn main() {
  let file = Path("runs/weights.bin");
  println(file.parent.name.upper(), file.name);
}
```

```text
RUNS weights.bin
```

Calling `file.name()` is an error because the value is a string.
Read `file.name` directly. A callable attribute such as a registered
layer uses its own call signature.

## Rules

- Accept `name: Type;` in a file-local `#[pyi] impl`. Resolve the
  owner, type names and `Self` exactly as for method results. Apply
  the declaration to all aliases of that Python path in this file,
  independent of declaration order. Other files keep their own types.
- An attribute and a method on the same owner cannot claim the
  same name. Report both locations for duplicates. A constructor
  and the invocation protocol describe different operations.
- Accept checked scalars, Python references, fixed tuples and
  distinguishable unions of these types. An explicit `PyObject`
  leaves a read dynamic. Reject a type that would snapshot mutable
  contents, such as `[int]` or `bytearray`, even inside a tuple or
  optional. Use a [live Python container](0306-live-python-containers.md)
  to check individual reads or `PyObject` for a dynamic value.
- Look up the local declaration first, ahead of type sources.
  As for inferred fields, read the Python attribute once, validate
  the result and preserve object identity and exceptions. Check a
  callable attribute before evaluating its arguments. Let the
  actual Python object handle the call. Assignments still use
  Python's setter without reading or checking the old value.
- Both Python hosts share these rules. Wasm rejects Python imports.

## Alternatives and costs

A one-off `$Tensor` check works without any declarations. Repeating
it can hide a mismatch at another call site. A separate stub file
may also hide useful declarations from the original package.
A local signature requires maintenance when the library changes
and a stale annotation can fail at runtime.

## Compatibility

This adds syntax inside a previously method-only block. Existing
methods and source discovery keep their behavior. It does not
install a field, call a getter during checking or change wheel
dependencies.

## Verification

Run the guide, invalid declarations, aliases, ordering, descriptors,
unions, runtime failures and callable fields on both hosts. Check
a real PyTorch parameter, hooks and gradients with discovery off.

## Open questions

Different instances of the same Python class may have different
registered children. A declaration for the whole file cannot express
that distinction on its own.

## Decision and evidence

Implemented after local discussion and Codex self-review.
Reusing [checked attribute reads](0261-python-attribute-reads.md)
keeps descriptors, instance checks and evaluation order identical
for local and discovered fields. [Field tests](../tests/cli/python_fields.rs)
exercise the guide, invalid declarations, file isolation, dynamic
fields, error recovery and callable lookup. The [PyTorch test](../tests/cli/pyi.rs)
verifies that the declared weight is the original parameter and
that calls still run hooks and propagate gradients on both hosts.
