# RFC 0183 · Python keyword arguments for Goo exports

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Named arguments](0043-named-arguments.md), [default parameters](0044-default-parameters.md), [parameter patterns](0132-parameter-patterns.md), [Python callbacks](0167-python-callbacks.md), [wheels](0176-python-wheels.md)

## Problem

Replacing a function in a Python package often means keeping calls
such as `train(model, inputs=x, targets=y)`. Goo already knows each
declared argument's name. The bytecode writer gives exported wrappers
internal register names and the native extension accepts ordinary
inputs only by position. A Python caller has to rewrite these calls
or maintain a separate wrapper.

## Guide

From the checkout, build [the numbers package](../examples/numbers/src/lib.goo)
for the local Python version. This example uses CPython 3.14.

```sh
goo build examples/numbers -t python -o target/goo_numbers.pyc
PYTHONPATH=target python3 -P -c 'import goo_numbers as g; print(g.gcd(b=24, a=54))'
```

This prints `6`. Both `g.gcd(54, b=24)` and `g.gcd(54, 24)`
have the same result. The label `a` in `g.gcd(54, a=24)` repeats
the first argument and raises `TypeError`. Use `b=24` for the
second. The same client can import an extension built with
`goo build examples/numbers -t extension -o target/goo_numbers.so`.

The following Goo function could replace a Python utility while
keeping its public parameter names.

```rust
pub fn token_budget(rows: int, context: int, steps: int = 1n) -> int {
  rows * context * steps
}
```

From Python, `token_budget(8, steps=4, context=64)` gives `2048`.
Supply all three values in Python. The default for `steps` takes
effect when Goo code calls the declaration directly.

## Rules

- Apply this change to ordinary functions exported from the compiled
  package to Python. Keep the parameter labels used by Goo named
  calls. Keep private functions private. Reordering declarations or
  moving a dependency must leave the public interface unchanged.
- Positional values fill the first slots in order. A
  [keyword argument](https://docs.python.org/3.14/reference/expressions.html#calls)
  selects an unfilled slot by its exact source label. Accept keyword
  order independent of declaration order. Use `**mapping` for labels
  that are reserved Python words. Do not case fold or abbreviate names.
- A simple name or the outer name of `name @ pattern` supplies a label.
  A discard or unnamed pattern needs a positional value. Since all
  values are required, supply the whole prefix through the last
  unnamed slot positionally. For `f(x: int, _: int, y: int)` the
  valid mixed form is `f(1, 2, y=3)`. Synthetic register and pattern
  names do not become argument labels.
- Require each parameter once, including any that have Goo defaults.
  Raise `TypeError` for missing, extra, duplicate or unknown arguments
  before conversion or body execution. Keep the usual host conversions
  and exception behavior once the binding is valid. Python evaluates
  supplied expressions in their written order.
- Use [CPython parameter names and positional-only counts](https://docs.python.org/3.14/reference/datamodel.html#code-objects)
  in emitted bytecode. Native extensions can use
  [keyword-aware methods](https://docs.python.org/3.12/c-api/structures.html#c.METH_KEYWORDS).
  Keep the fast path for positional calls. Support
  `inspect.signature` on both targets for ordinary ASCII signatures
  with Python-compatible identifiers.
- Retained callbacks accept positional inputs as before. Kernel inputs
  stay positional, with the existing special `out=` option on supported
  extension calls. Preserve the Wasm, C, PTX and native executable
  call conventions, and Goo's own name resolution and defaults.

## Alternatives and costs

An extra Python wrapper can translate arguments but needs to be
shipped and kept in sync with each Goo signature. Keeping labels in
the compiler adds metadata to the outputs. Parameter names are now
part of the Python interface. Renaming one can require a caller update.

## Compatibility

All previously documented positional calls remain valid. Bytecode
callers relying on incidental names such as `v0` should pass the
declared label or use a position. Goo default expressions can refer
to earlier values and run effects. Providing these from Python would
require a separate choice about when those expressions run and how
they appear in introspection.

## Verification

Test pure and mixed calls, duplicate, missing, invalid and wide input,
non-ASCII names, reserved words, outer and discarded patterns, defaulted
parameters, host conversions, exceptions and reentry. Inspect ordinary
signatures. Run on CPython 3.12 through 3.14, import fresh wheels,
exercise the trainer, check kernel output and callback rules, and
compare packages after file reordering on every target.

## Open questions

Allowing Python omission of defaulted parameters, type stubs and
introspection for labels outside Python's identifier grammar can
be designed separately.

## Decision and evidence

Implemented shared [parameter labels](../src/python/parameters.rs)
for CPython bytecode and [native extension calls](../src/native/extension.c).
Plain positional calls avoid the native keyword lookup. Binding
checks happen before host conversions. Releasing a partially bound
tuple before reporting a bad keyword lets a string subclass call
back into the same module safely.

[Python clients](../tests/fixtures/python_keywords.py) and
[order checks](../tests/cli/python_keywords.rs) exercise all three
CPython versions, both build targets, signatures, patterns, Unicode,
reserved words, 300 inputs, reentry, error cleanup, kernel calls and
retained callbacks. [Installed clients](../tests/wheel_install.py)
use the same names through both trainer wheels. See the
[migration guide](../docs/python.md#call-a-goo-function-by-name).
