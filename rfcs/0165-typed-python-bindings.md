# RFC 0165 · Typed Python function bindings

**Status** Proposed
**Opened** 2026-12-20
**Related work** [Python imports](0141-python-imports.md), [native hosting](0143-native-python.md), [extensions](0144-python-extensions.md), [Python member names](0149-python-member-names.md)

## Problem

Migrating a Python program often starts with small wrappers around
libraries that remain in Python. A wrapper can check its Goo arguments,
but writing `int(f(x))` accepts a numeric string or truncates a float.
The call can appear to work after a library changes its contract.
Repeated conversions also hide which Python functions the program
expects to implement a particular interface.

## Guide

Declare the Goo signature and name a Python callable imported in this
file. The declaration can precede or follow its callers and imports.

```rust
use python::math;
use python::builtins::len as py_len;

fn main() {
  let scores = [9.0, 16.0, 25.0].map(root);
  println(count(scores), scores);
}

fn root(x: float) -> float = math::sqrt;
fn count(values: [float]) -> i32 = py_len;
```

```text
3 [3.0, 4.0, 5.0]
```

Run the program with `goo run file.goo -t python`. Native hosting on
Linux also supports these declarations with `-t native` and matching
CPython development files. Python code can call a public binding through
a Goo library or native extension.

With `fn root(x: float) -> i32 = math::sqrt;` even `root(4.0)`
raises `TypeError` because the square root returns a float. Declare a
`float` result and round it explicitly if an integer is needed. A
call such as `root("4")` already fails the Goo type checker.

## Rules

- Use `fn name(parameters) -> result = target;`. The target is a
  Python name imported with `use` in the same file, or one member
  selected with `::` from such a name. Aliases, grouped imports and
  Python keyword members have their usual meaning. The declaration
  resolves the target in its enclosing file, outside its parameter
  bindings. `host::operation` retains its reserved meaning here.
  Direct dotted paths, arbitrary expressions and Goo call targets
  are invalid. No implicit Python import is added.
- These are ordinary Goo functions for visibility, declaration order,
  overload selection, type aliases, default arguments, callback
  references, lexical uniform calls and method priority. Accept
  non-generic functions without attributes. A parameter pattern still
  binds one argument. Use the normal checked Goo argument types and
  order. Unsupported parameter types are diagnosed at the declaration
  even when there are no callers.
- Resolve imports at artifact load as in RFC 0141. When a declaration
  names a member, read that attribute once per call. Forward one
  Python positional argument per parameter in declaration order,
  including any defaulted values. Input conversions and identity follow
  the existing Python call rules. For named Python arguments, use a
  Goo body with an ordinary Python call and explicit labels.
- A `PyObject` return preserves the original Python object, including
  tensor identity, device and gradient history. An omitted result or
  `()` discards the return after a successful call. A `None` result
  requires Python `None`.
- For `bool`, `int`, `float`, `complex`, `str`, `bytes` and `bytearray`
  require the exact corresponding built-in Python type. A subclass
  can have different arithmetic or conversion behavior. Use `PyObject`
  for those values or an explicit wrapper to convert them. `i32`
  requires an exact Python `int` within the signed 32-bit range.
  In particular, Python `True` fails both integer declarations.
  Return a snapshot for a `bytearray`. Other result types, including
  parameterized Goo collections and callbacks, are rejected.
- A return type mismatch raises `TypeError`. An integer outside
  `i32`, a magnitude exceeding 134,217,728 bits or a binary or UTF-8
  result larger than 16 MiB raises `OverflowError`. Unencodable
  strings fail UTF-8 validation. Attribute and call failures preserve
  their Python exceptions. A mismatch never calls a conversion hook
  on the unexpected result.
- The compiler does not import Python or inspect a signature at build
  time. Missing attributes, non-callable objects and mismatches with
  the installed library's signature surface when called. The binding
  uses existing Python target selection and prevents a Wasm build.

## Alternatives and costs

A handwritten Goo wrapper can express custom policies for conversion,
keywords and optional values. The declaration covers the simpler
fixed-signature case. Stub file generation can reduce repetitive typing
but would need rules for Python unions, optional packages and versions.
Exact checks are a small additional runtime cost and keep a mismatched
scalar from silently crossing into typed Goo code.

## Compatibility

Existing Python calls still return `PyObject`. Existing explicit scalar
conversions and portable host bindings retain their rules. No change to
the portable file or process interface is needed. The compiler gains a
checked result operation for Python hosts.

## Verification

Exercise the guide and an actual training dependency on CPython 3.12
through 3.14 where installed, native applications and compiled extensions.
Check lexical imports, aliases, package order, callbacks, defaults,
overloads, keyword members, identity, snapshots, exceptions, exact
types, scalar limits and missing or wrong declarations. Run earlier
programs and compare generated artifacts on all targets.

## Open questions

Catching Python exceptions as Goo results, adapters for callbacks,
typed collections and tensor descriptors are separate decisions.

## Decision and evidence

Proposed to make imported Python call contracts explicit and reusable.
