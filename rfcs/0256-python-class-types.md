# RFC 0256 · Use imported Python classes as checked Goo types

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python imports](0141-python-imports.md), [typed bindings](0165-typed-python-bindings.md), [type ascription](0255-postfix-type-ascription.md)

## Problem

An alias for `PyObject` documents an intent but accepts any object.
A Python library may hand a caller a live tensor, model, path or stream.
Goo needs to share that object across calls, distinguish its class and
check the boundary without rebuilding it.

## Guide

```rust
use python::pathlib::Path;
use python::PyObject;

fn filename(p: Path) -> str { p.name$str }
fn as_object(p: Path) -> PyObject { p }

fn main() {
  let raw = Path("models/checkpoint.bin");
  let p = raw$Path;
  println(filename(p));
  assert(as_object(p) is raw);
  assert(PyObject::attempt(() => p.name$Path).is_err());
}
```

```text
checkpoint.bin
```

`filename("file")` is a static error. A Python class in a type
position denotes an instance. `Path` in value position still
denotes the imported callable.

## Rules

- Resolve a Python member in a type position using the ordinary
  lexical import environment. `use python::pathlib::Path as FilePath;`
  and `use python::pathlib;` with `pathlib::Path` select the same
  nominal type. Aliases and generic Goo functions may use it.
  A module alone is not an instance type. Class type arguments
  require a separate design.
- Use the full Python import path as the static identity. Keep
  distinct paths distinct even if Python happens to re-export
  the same class. Never import Python during checking.
- Accept a class reference where Goo expects `PyObject`. Check a
  `PyObject` where a class is explicitly required, including a typed
  binding, parameter, result or postfix annotation. Check the class
  at entry from Python, in callbacks, and in checked containers.
  Reject an implicit assignment between distinct known classes.
  A deliberate `$OtherClass` on a Python reference can test another
  view of the object, for example a more specific subclass.
  [RFC 0307](0307-multiple-dispatch.md) also permits a `multi fn`
  group to select a class using the live object.
- The runtime checks that the imported member is a class, then uses
  Python's instance test. Subclasses and Python's normal instance
  hooks work. A mismatch raises `TypeError`. An exception from a hook
  propagates through the usual Python recovery rules. Never call a
  constructor to satisfy a check.
- A checked reference keeps Python identity and uses Python dispatch
  for calls, attributes, arithmetic, indexing, iteration and context
  management. Unknown operations still return `PyObject`. No
  capitalization convention implies a constructor signature.
  `is` retains its existing identity meaning for Python values.
  Scalar Goo checks keep their exact-type rules.
- Importing a class requires a Python host. Wasm rejects the same
  program. Both Python bytecode and the native host use the same
  class path, including in exported signatures.

## Alternatives and costs

A fresh Goo wrapper for each library requires users to maintain the
same description twice. Runtime instance checks add a small cost at
dynamic boundaries and may invoke Python code. Static class names
cannot prove Python inheritance, so explicit checks remain useful.
This feature makes no claim about tensor dtype, device or shape.

## Compatibility

Existing `PyObject` aliases continue to work. Existing import syntax,
package isolation, dynamic Python calls and Goo method dispatch stay
available. Users can change one signature at a time.

## Verification

Exercise imported and qualified names across files, aliases, invalid
types, subclass checks, errors, callbacks, containers, typed bindings
and recovery on both Python hosts. Verify that compilation of a missing
library needs no Python installation and that Wasm rejects the import.
With PyTorch installed, pass a tensor through Goo, compare object
identity and backpropagate through the original graph.

## Open questions

How should a class acquire signatures for constructors and methods?
A separate proposal will describe `#[pyi]` declarations.

## Decision and evidence

Implemented after the local design discussion and Codex self-review.
The [class tests](../tests/cli/python_classes.rs) cover qualified and
aliased imports, file and block scope, conversion diagnostics, absent
libraries and Wasm selection. The [Python client](../tests/fixtures/python_classes.py)
checks instance errors, subclass identity, exceptions, nested inputs and
results, dynamic operations, overloads and escaping callbacks. The
focused tests passed on bytecode and native hosts with CPython 3.12,
3.13 and 3.14. The optional PyTorch CPU test also passed on both hosts
with CPython 3.14. A real linear layer preserved tensor references and
produced the expected input and parameter gradients. See the
[Python guide](../docs/python.md#use-an-imported-class).
