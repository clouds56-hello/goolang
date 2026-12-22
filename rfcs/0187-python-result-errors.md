# RFC 0187 · Expose Goo Result errors to Python

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Checked Python calls](0166-python-results.md), [extensions](0144-python-extensions.md), [named arguments](0183-python-keyword-arguments.md), [defaults](0184-python-default-arguments.md)

## Problem

A portable tokenizer reports `Result<[int], str>` to other Goo packages.
A Python project expects a list of IDs or an exception it can catch for
malformed input. A second wrapper written in Python would duplicate
the public interface.

## Guide

Put this function in `tokens.goo`.

```rust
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
function can propagate the error with `!`. For a Python binding
returning an exception object, use `Result<T, PyObject>` on the
public function to pass the exception back to Python.

## Rules

- Apply these rules automatically to the outer `Result<T, E>` at a Python
  entry point, including a type alias or an inferred result. This covers
  bytecode exports, native Python extensions, bound methods and callbacks.
  The generated stub exposes the success type.
- Bind and check arguments, evaluate defaults and execute the Goo body
  in normal order. `Ok(value)` returns the usual representation of `T`.
  Unit returns Python `None`. Keep the target's ordinary rules for the
  success type. A native extension can expose a list of integers but
  still rejects a record as a success value.
- For `E = str`, raise `ValueError(message)` with one argument, preserving
  Unicode and embedded zeroes. A `NoneError` supplies its `message`.
  For another error with a Python representation, raise
  `ValueError(payload)`. A tuple remains a single argument.
- For `E = PyObject`, raise the original exception instance, preserving
  its identity. Accept instances of `BaseException` including subclasses.
  A class or another non-exception object in this position raises
  `TypeError`. Never instantiate a class supplied as error data.
- For an error union, apply the rule of the active arm. For a domain
  error without a Python representation, use the Goo display text as
  the `ValueError` message. If the type has no display operation, the
  message names the type. Use `map_err` for a stable public message.
- Unexpected Python exceptions continue to propagate. A checked binding,
  `PyObject::attempt` or a suitable Goo manager explicitly captures
  incoming Python exceptions. The return convention alone does not.
- Goo callers keep the checked result and ordinary Goo type rules. A
  stored result remains a tagged value. Wasm and C hosts receive the
  complete result. A portable signature stays independent of Python.

## Alternatives and costs

A public tuple would require Python clients to remember a private tag
convention. A per-function attribute made the Python signature differ
between functions with the same Goo result type. One rule also covers
callbacks created from a lambda or a bound method.

## Compatibility

The automatic behavior in [RFC 0302](0302-python-result-propagation.md)
replaces the former opt-in. Remove the Python raises attribute, keep the
Goo return type, and regenerate Python stubs. Python callers that consumed
an outer pair should now handle exceptions. Nested results remain data.

## Verification

Compare bytecode and extension calls on CPython 3.12 through 3.14.
Check aliases, identity, messages, active exception context, cleanup,
reentry, success conversion, defaults, callbacks and installed clients.
Verify diagnostics, file order, dependencies, stubs and standalone targets.

## Open questions

A package-specific Python exception hierarchy would require a separate
design for type identity and imports.

## Decision and evidence

The [bytecode boundary](../src/python.rs) and
[extension boundary](../src/native/python.rs) apply the same conversion.
The [host tests](../tests/cli/python_raises.rs) execute the guide and
the [shared client](../tests/fixtures/python_raises.py) on both targets.
The [wheel test](../tests/wheel_install.py) checks the installed interface.
