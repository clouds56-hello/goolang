# RFC 0187 · Expose Goo Result errors to Python

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Checked Python calls](0166-python-results.md), [extensions](0144-python-extensions.md), [named arguments](0183-python-keyword-arguments.md), [defaults](0184-python-default-arguments.md)

## Problem

A portable tokenizer can report `Result<[int], str>` to other Goo
packages. A Python project expects a list of IDs, or an exception it
can catch for malformed input. Today the native extension rejects
this result type. An assertion loses the error message. A second
wrapper written in Python would duplicate the public interface.

## Guide

Put this function in `tokens.goo`.

```rust
#[python(raises)]
#[python(defaults)]
pub fn token_id(id: int, size: int = 256n) -> Result<int, str> {
  if id < 0 || id >= size {
    return Result::Err(f"token {id} outside vocabulary of size {size}");
  }
  Result::Ok(id)
}
```

Build `goo build tokens.goo -t python -o tokens.pyc` or use
`-t extension -o tokens.so` in a separate directory. In a matching
Python interpreter in that directory, call the function by name.

```python
import tokens

assert tokens.token_id(id=20) == 20
assert tokens.token_id(300, size=512) == 300
try:
  tokens.token_id(300)
except ValueError as error:
  assert error.args == ("token 300 outside vocabulary of size 256",)
else:
  raise AssertionError("missing token error")
```

The Goo expression `token_id(300).is_err()` is still true. A Goo
function can propagate the error with `?`. For a Python binding
returning an exception object, use `Result<T, PyObject>` on the
annotated public wrapper to pass the exception back to Python.

## Rules

- Reserve the exact unqualified attribute `#[python(raises)]` for a
  public, non-generic ordinary function. Use it at most once. It can
  be combined with `#[python(defaults)]` in either order. Keep other
  declaration macros named `python` available. Reject methods, tests,
  kernel and protocol attributes, foreign bindings and overloads.
- Require a `Result<T, str>` or `Result<T, PyObject>` return type,
  including equivalent type aliases. Reject `Option<T>`, bare `T`
  and `Result<T, int>`. Check the success type against the target's
  normal export rules. The native extension can expose a list of
  integers but still rejects a record as the success value.
- Translate exactly one outer result at the Python call boundary
  after argument binding, default evaluation and completion of the
  Goo body. `Ok(value)` returns the ordinary representation of the
  value, including `None` for unit. `Err(message)` with a `str` error
  raises `ValueError(message)` with one argument, preserving Unicode
  and embedded zeroes.
- `Err(object)` with a `PyObject` error raises that same exception
  instance. Accept instances of `BaseException` including subclasses.
  A class, string or any other non-exception object in this slot
  raises `TypeError`. Never instantiate an exception class supplied
  as data. Python failures that occur during a call propagate as
  usual. Do not translate exceptions already in flight.
- Goo callers, functions passed as values, callbacks and dependency
  imports retain the checked result and the ordinary Goo type rules.
  A library exposing only string errors stays portable. Wasm and C
  hosts see the existing result representation.

## Alternatives and costs

A public tuple can carry a status plus data on both Python hosts.
Every client would then need to remember the convention. Translating
all results would change existing bytecode clients. An explicit
attribute lets a package author pick the Python interface and keeps
portable callers independent of Python. The error type determines
how a failure crosses the boundary, so domain-specific error enums
need an explicit conversion such as `map_err`.

## Compatibility

Preserve unannotated call behavior, the established signatures and
target limits. No change to the internal result layout, calling order,
kernel dispatch, or available Python callback types. A preexisting
declaration macro using exactly this spelling can be qualified.

## Verification

Compare bytecode and extension calls on CPython 3.12 through 3.14.
Check both error types, embedded zeroes, identity, cleanup and
reentry, success conversion, positional and named calls, defaults,
aliases and existing exceptions. Verify diagnostics, file order,
dependencies, installed clients and standalone artifacts.

## Open questions

Mapping domain-specific enum variants to exception types and
extending this behavior to Python callbacks are separate decisions.

## Decision and evidence

Both Python targets now unwrap an annotated outer result after
the Goo function returns. Keeping this in the [bytecode wrapper](../src/python.rs)
and [extension wrapper](../src/native/extension.rs) preserves Goo
calls, checked bindings and stand-alone representations.

The [host tests](../tests/cli/python_raises.rs) compare both targets
on CPython 3.12 through 3.14. They cover aliases, defaults,
keyword arguments, nested calls, identity, message contents,
release after failure and invalid declarations. Native and Wasm
binaries match those without the attribute. [Installed wheels](../tests/wheel_install.py)
also returned positive numbers and raised the expected exception without
their source tree.
