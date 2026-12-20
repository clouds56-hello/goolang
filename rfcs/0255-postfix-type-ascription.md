# RFC 0255 · Check a value with `$Type` and convert it with `.as::<Type>()`

**Status** Implemented
**Opened** 2026-12-20
**Related work** [macros](0152-compile-time-macros.md), [Python bindings](0165-typed-python-bindings.md), [Python result checks](0194-python-sequence-results.md), [exception handling](0248-python-attempt.md)

## Problem

A dynamic Python call can return a useful object in the middle of a
chain. Goo needs a compact way to check the result at that point.
Asking Python to convert a string or a boolean to an integer is a
different operation from checking that it returned an integer.

## Guide

```rust
macro checked<$T>($value) { $value$$$T }
macro numbers($value) { $value$$[int] }

fn main() {
  let values = @numbers([1, 2, 3]);
  let count = @checked::<int>(4);
  println(values.len(), count, "42".as::<int>());
}
```

```text
3 4 42
```

The suffix can also appear before a method.

```rust
use python::json;
use python::PyObject;

fn main() {
  let names = json::loads("[\"a\", \"b\"]")$[str];
  println(names.len(), json::loads("42")$int);
  println(json::loads("\"42\"").as::<int>());
  assert(PyObject::attempt(() => json::loads("true")$int).is_err());
}
```

The Python example prints `2 42` and `42`. The failed check rejects
Python `True`. A static `"42"$int` fails during checking. Use
`"42".as::<int>()` to request parsing instead.

## Rules

- `expr$Type` is a left-to-right postfix operation, on the same level
  as indexing, calls, field selection and `?`. Evaluate the operand
  exactly once. Write the suffix attached with no spaces and keep it
  on the same line as its operand. Break long chains before a dot.
  Parenthesize a union type to distinguish it from bitwise or.
  Keep generic arguments attached to the type name. A separated
  `<` starts a comparison after an ascription.
- A static ascription supplies type context just like a typed binding.
  It can resolve literals, empty lists and generic calls. A conflicting
  known type is an error. It does not invoke a constructor. In a
  block, conditional, match or loop, each result path gets the check.
  Only the path taken executes it.
- A `PyObject` can be ascribed a checked Python binding result type.
  Reuse the same exact scalar checks, collection checks and snapshot
  rules. A mismatch raises a Python `TypeError` at the ascription
  and can be handled by `PyObject::attempt`. Keep opaque Python
  references intact. More Python reference types can extend the same
  check in a later RFC.
- `expr.as::<T>()` uses the built-in one-argument conversion for
  `i32`, `int`, `float`, `complex`, `bool`, `str` or `bytes`, including
  aliases for these types. The destination is explicit and no extra
  arguments are accepted. Existing constructor spellings remain valid.
- In template code, write `$$` to express the postfix dollar. A single
  dollar still introduces a capture such as `$input`. In particular,
  `$input$$int` checks an expression capture. At ordinary invocation
  sites use a single postfix dollar as usual.
- A macro may declare type parameters before its expression parameters,
  for example `macro checked<$T>($x)`. Supply the corresponding
  types with `@checked::<int>(x)`. Capture a type with `$T` in a
  type position. Accordingly `$x$$$T` checks `$x` with the supplied
  type. Type arguments retain the caller's lexical environment.
  The compiler checks arity, capture kind and expansion limits.

## Alternatives and costs

Using `%` makes a remainder expression ambiguous with an annotation.
A conversion alone can hide an unexpected Python result. Explicit
checks add work on a dynamic boundary, especially for a whole list.
Use a reference to avoid importing a container when a snapshot is
unnecessary.

## Compatibility

Postfix dollar was previously invalid. Existing expression captures
and declaration macros retain their syntax. The specialized dot form
`.as::<T>()` is reserved for conversion. Use `as::<T>(value)` for a
free function with that name. No change to remainder,
ordinary type inference or Python imports is required. Static checks
and conversions work on Wasm, CPython and native builds. Dynamic
objects continue to require a Python host.

## Verification

Run both examples, check ordering through calls and failed checks,
compare host conversions, exercise nested results and macro hygiene
across files, and reject invalid targets, arities and malformed escapes.
Check generic specialization and comparison boundaries.

## Open questions

None for these two spellings.

## Decision and evidence

Implemented after the local syntax discussion and Codex self-review.
The [portable tests](../tests/conformance/ascription.rs) run the guide
and exercise constants, inference, comparisons, conversions and typed
macro captures. The [host tests](../tests/cli/ascription.rs) cover
the second guide, lexical scope and [Python checks](../tests/fixtures/ascription.py)
on bytecode and native builds. The [diagnostics](../tests/macros.rs)
exercise invalid escapes, arity, conflicting types and bounded expansion.
Focused tests passed on CPython 3.12, 3.13 and 3.14 with native
conformance enabled, including branch execution and overflow behavior.
The [language guide](../docs/language.md#check-or-convert-a-value)
records the formatting convention.
