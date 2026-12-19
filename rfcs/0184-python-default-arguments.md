# RFC 0184 · Opt-in Goo defaults for Python calls

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Default values](0044-default-parameters.md), [declaration macros](0152-compile-time-macros.md), [Python keyword arguments](0183-python-keyword-arguments.md)

## Problem

A Python trainer often calls `evaluate(model, path)` and specifies
`batch_size=8` only when needed. Today every Goo export requires
a value for every slot in Python. A separate wrapper in Python has
to know the defaults, including any calculations that use earlier
arguments. Switching on omissions for every function would change
existing Python APIs that deliberately require all arguments.

## Guide

Save this as `schedule.goo`.

```rust
#[python(defaults)]
pub fn token_budget(
  rows: int, context: int = 64n, steps: int = 1n,
) -> int {
  rows * context * steps
}

#[python(defaults)]
pub fn limit(start: i32 = 0, end: i32 = start + 16) -> i32 {
  end
}
```

Run `goo build schedule.goo -t python -o schedule.pyc` and use a
matching interpreter in the build directory. To try an extension,
build `schedule.so` with `-t extension` in a separate directory.

```python
from inspect import signature
import schedule

assert schedule.token_budget(8) == 512
assert schedule.token_budget(8, steps=4) == 2048
assert schedule.limit() == 16
assert schedule.limit(start=5) == 21
assert schedule.limit(end=7) == 7
assert signature(schedule.limit).parameters["end"].default is ...
```

`schedule.token_budget(steps=4)` raises `TypeError`. Supply `rows`
as in `schedule.token_budget(rows=8, steps=4)`. The signature uses
`Ellipsis` because `end` may have a different value on every call.

## Rules

- `#[python(defaults)]` selects an ordinary public package function
  with a Goo body and at least one expression default. Every optional
  parameter needs a whole-argument label. An outer name on a pattern
  works. Keep the existing positional prefix for required patterns.
  Reject duplicates, methods, tests, kernels, generic or overloaded
  declarations, bindings, and `using` parameters. Declaration macros
  can still wrap the body. Reserve only this unqualified spelling.
- Apply the attribute at the Python entry point of the package that
  exports the function. Require every argument on unannotated
  exports and on stored callbacks. Preserve direct Goo call rules.
- For an optional slot, omission and the Python singleton
  [`Ellipsis`](https://docs.python.org/3.14/library/constants.html#Ellipsis)
  both request the initializer. Test by identity. A required argument
  still receives its supplied value, even if that value is `...`.
  `None` is always a supplied value. Apply the usual conversion rules.
- Finish binding all supplied arguments, then check or convert them
  as for a full call before invoking any initializer. Duplicate, missing
  required and unknown arguments fail even when the supplied value is
  `...`. Supplying a later keyword can leave earlier optional slots open.
- Evaluate just the missing expressions once in declaration order on
  each call. Use the same compiled initializers, private declarations
  and earlier parameter values as direct Goo calls. An error ends the
  call before subsequent initializers or the body. Preserve Python
  exceptions across reentry. Import and introspection run no defaults.
- For ordinary Python-compatible signatures, `inspect.signature`
  displays `Ellipsis` on each optional parameter. Passing the result
  of [`apply_defaults()`](https://docs.python.org/3.14/library/inspect.html#inspect.BoundArguments.apply_defaults)
  back to the function requests the same initializers.

## Alternatives and costs

[Python function definitions](https://docs.python.org/3.14/reference/compound_stmts.html#function-definitions)
can share an object computed at definition time. Goo defaults can
allocate a fresh mutable value or use an earlier input. Reusing a
single object would change those semantics. Keeping a marker visible
in signatures costs a comparison per optional slot and reserves
`...` for omissions, including optional `PyObject` parameters. Leave
off the attribute when callers need to pass the singleton as data.

## Compatibility

Ordinary declarations keep the full host arity from RFC 0044.
The attribute changes only the bytecode and native extension call
boundaries, including installed wheels. Preserve full-arity Wasm,
standalone native and kernel calls. A Python-only default must not
add a Wasm host import. A custom declaration macro using precisely
`#[python(defaults)]` can use a qualified name or an alias instead.

## Verification

Run both forms of the guide on CPython 3.12 through 3.14. Compare
required and optional patterns, positional skips, later keywords,
mutable results, prior arguments, exception identity, reentry and
lifetime. Check diagnostics, file order, imports, unused helpers,
legacy arity, Wasm imports and installed trainer clients.

## Open questions

Additional Python export options and static typing information can
be proposed separately. Keep the initial feature explicit per function.

## Decision and evidence

Implemented per-call defaults through the existing checked
[initializer functions](../src/check/generated/defaults.rs).
The [linker](../src/link.rs) keeps their dependencies reachable
through the Python interface. Standalone code excludes initializers
needed only by the Python wrapper. The bytecode and extension
targets both use `Ellipsis` for omission and preserve `None` as data.

The [guide and host checks](../tests/cli/python_defaults.rs)
ran on CPython 3.12, 3.13 and 3.14, including mutable defaults,
ordered effects, 300 chained parameters and nested failures.
[Compiler tests](../tests/defaults.rs) cover invalid declarations,
macro compatibility, scope, file order and Wasm import pruning.
[Installed training clients](../tests/wheel_install.py) used the
shorter model, token, optimizer and evaluation calls and resumed
with matching weights on CPU.
