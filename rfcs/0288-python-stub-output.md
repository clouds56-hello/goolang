# RFC 0288 · Generate Python stubs from Goo exports

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Python wheels](0176-python-wheels.md), [Argument names](0183-python-keyword-arguments.md), [Defaults](0184-python-default-arguments.md), [Checked errors](0187-python-result-errors.md), [Reading stubs](0259-python-type-sources.md), [Instance methods](0286-python-instance-methods.md)

## Problem

After moving a typed function from Python to Goo, a caller can still
import and run it. In a local test mypy could not find declarations
for either the `.pyc` or `.so` module. It inferred `Any` and missed both
a bad argument and a misspelled keyword. Maintaining a second copy of
each public signature gets harder whenever an export changes.

## Guide

Save this as `transforms.goo`.

```rust
#[python(defaults)]
pub fn shift(value: int, step: int = 1n) -> int { value + step }

#[python(method)]
pub fn apply(self, value: int) -> int { self.adjust(value)$int }
```

Save this Python client as `client.py`.

```python
from typing import assert_type
import transforms


class Model:
  apply = transforms.apply

  def adjust(self, value: int) -> int:
    return value * 2


assert_type(transforms.shift(1, step=3), int)
assert transforms.shift(1) == 2
assert_type(Model().apply(2), int)
assert Model().apply(2) == 4
```

Build and check the client with a matching interpreter.

```sh
goo build transforms.goo -t python --out-dir out
goo build transforms.goo -t pyi --out-dir out
MYPYPATH=out mypy --strict client.py
PYTHONPATH=out python3 client.py
```

The static check succeeds and the program exits silently. Change
`step=3` to `steps=3` and mypy reports an unexpected keyword. The same
declarations work for `-t extension`. A project with its own stubs
directory can use `--out-dir stubs`.

## Rules

- `goo build -t pyi` writes one UTF-8 `.pyi` declaration file for the
  checked package. Use the build directory by default, replace hyphens
  in the package name with underscores as for extension modules, and
  support `--out-dir` and `-o`. Match the module's import name when a
  wheel or binary uses a custom name. `goo check -t pyi` validates the
  declarations in memory. There is no executable, test or CUDA target
  for a stub. Neither operation needs a Python process.
- Emit a stable generated header. Refuse to replace an existing file
  without that header. Keep the previous output on check, generation
  or write failures. Other build targets do not generate stubs.
- Include public functions and constants of this package. Omit
  private helpers, dependency internals, compiler symbols and any
  entry point that is private. Use deterministic ordering and private
  import aliases that cannot hide an export. A constant uses `Final`.
- Use the Python wrapper's parameter order, names and positional-only
  prefix. Only defaults offered to Python get `= ...`. Do not evaluate
  expressions. Keep the receiver in a method's signature.
  [RFC 0289](0289-python-assigned-methods.md) adds a comment to
  preserve instance binding for other Goo callers. Every exported
  `Result<T, E>` shows its success type `T`. Runtime exceptions stay
  outside the Python return annotation.
- Describe scalar types with Python built-ins. Both Goo integer types
  map to `int`. Unit and `None` map to `None`. Keep the structure of
  lists, tuples, dictionaries, sets, unions, callbacks and live
  iterables and mappings. Reference Python classes by import path.
  A Goo view exposes its underlying class. Preserve named Python
  `TypedDict` types. Use `Any` for dynamic positions or opaque internal
  representations. A unit callback accepts any Python return value,
  which the adapter discards. Show its result as `object`. Kernel
  arguments and results use `Any`, with positional inputs and the
  native extension's optional `out` keyword. Only the native extension
  supports the additional tensor and output forms.
- Keep valid Unicode names. A label that cannot be spelled safely in
  Python source gets a positional placeholder. Extend the prefix through
  that slot. Reject a public symbol that cannot be represented, such
  as `pub fn class() {}`. Rename that export or supply a project stub.
  In particular, avoid silently changing a name through
  [Python identifier normalization](https://docs.python.org/3/reference/lexical_analysis.html#identifiers).

## Alternatives and costs

Projects can still write more precise declarations by hand. Runtime
introspection would have to load the module and all its dependencies
and cannot recover every annotation. A separate build target lets CI
regenerate the declarations alongside a binary. The two outputs can
drift when a project forgets that step.

Type checkers may accept some values the runtime rejects, such as
`bool` where Goo requires an exact Python integer. A stub cannot
express `i32` wrapping, per-call default effects, a live object's
identity, tensor shapes or a Goo view's additional checks.

## Compatibility

Keep build defaults, runtime behavior, WebAssembly and wheel contents
unchanged. Goo currently produces single-module wheels. The
[typing distribution specification](https://typing.python.org/en/latest/spec/distributing.html)
does not support advertising bundled type information for that
layout. Use a [local stub directory](https://mypy.readthedocs.io/en/stable/stubs.html)
when checking a caller of an installed wheel. The generator itself
is Rust code. A stub contains no Python implementation.

## Verification

Check determinism under file and declaration reordering, import
collisions, Unicode, private names, invalid exports and existing
files. Run both compiled modules with the guide. Check positive and
negative examples with mypy. Use a generated stub as an input to a
second Goo package and test against a real project.

## Open questions

Packaging declarations for automatic discovery after installation
and richer types for accelerated kernels are separate decisions.

## Decision and evidence

The initial probe had the same missing import with both module formats.
A [separate generator](../src/python/stubs.rs) keeps the public names,
positional prefix and defaults in sync with the wrappers. During
review, strict checking exposed a bare `dict` for a named Python
view. Its individual reads can be checked even when fields are absent,
so the generator uses `dict[Any, Any]` for the underlying class.

The [client checks](../tests/cli/python_stubs.rs) exercise the guide,
[tokenizer](../docs/python.md#generate-type-declarations-for-python-callers),
reordered modules and another Goo caller. With the generated stub,
mypy 2.4 inferred `int` for `shift` and a bound `apply` and rejected
bad argument types, labels, optionality and constant assignment.
CPython 3.12–3.14 parsed the declarations of 90 functions from the
eight packages `bpe`, `datasets`, `tensors`, `byte_lm`, `byte_predictor`,
`causal_epoch`, `rotary_lm` and `train_ops`. All eight files passed
strict mypy checking with the installed PyTorch types.
