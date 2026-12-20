# RFC 0258 · Check a saved Python callable with a Goo function type

**Status** Implemented
**Opened** 2026-12-20
**Related work** [type ascription](0255-postfix-type-ascription.md), [class types](0256-python-class-types.md), [Python call signatures](0257-python-call-signatures.md)

## Problem

A Python library can choose a method at runtime, return a callable,
or wrap a function in a decorator. A file-wide declaration would
describe more than the single object selected here. Goo needs a
typed function value for passing that object to `map`, returning
it from a function or saving a bound method for later.

## Guide

```rust
use python::math;
use python::PyObject;

fn apply(f: (int) => int, n: int) -> int { f(n) }

fn main() {
  let root = math::isqrt$((int) => int);
  println(apply(root, 81), [4n, 25n].map(root));
  let wrong = math::sqrt$((int) => int);
  assert(PyObject::attempt(() => wrong(4)).is_err());
}
```

```text
9 [2, 5]
```

For a PyTorch object, `let forward = layer.forward$((Tensor) => Tensor);`
reads the bound method once. `forward(input)` then has a checked
`Tensor` result. To retain module call hooks, check `layer` itself
with `layer$((Tensor) => Tensor)`.

## Rules

- A postfix function type on a Python reference creates a Goo
  function value. The operand is evaluated once, then checked for
  callability immediately. A non-callable raises Python `TypeError`
  at the suffix. No trial call, signature introspection or
  construction occurs.
- Keep the callable alive in the function's closure. Pass the
  declared Goo inputs to the captured Python callable in positional
  order. Require argument types supported for Python calls. Goo
  checks arity and static types at every use. `root("81")` is an
  error during checking.
- Check each successful Python result using the same rules as a
  Python binding. `PyObject` retains any reference, a class requires
  an instance, a scalar or container gets its usual strict check
  and `()` discards a successful return. A wrong signature can
  still fail in Python. Exceptions propagate to the nearest handler.
- This syntax also works with a type alias. Checking an existing
  Goo function continues to require its declared type and does
  not cross a Python boundary.
- The function type carries no keyword labels or defaults. Direct
  calls with such arguments can use `#[pyi]` instead. A plain read
  of a Python method remains a Python reference.

## Alternatives and costs

A lambda that selects a method in its body repeats lookup at each
call. An explicit binding can describe one stable library entry
point. The inline form pays for a closure and a call through the
usual Python boundary. Multiple instances of one signature can
share the adapter body.

## Compatibility

A dynamic Python operand with this suffix was previously an unsupported
check. Bytecode and native Python hosts use the same callable check.
Wasm retains ordinary static Goo function ascriptions and rejects
Python imports.

## Verification

Run the guide, check non-callables before invocation and verify
that lookup runs only once. Exercise saved methods, multiple closures
of the same type, higher-order calls, callback round trips, class
and container results, exception recovery, arity and type errors.
Verify hook and gradient behavior on an existing Python model.

## Open questions

None for positional signatures.

## Decision and evidence

Implemented following the local discussion and Codex self-review.
The [compiler](../src/check/python.rs) captures the callable once and
shares generated function bodies by signature. The
[host suite](../tests/cli/python_callable.rs) and
[Python client](../tests/fixtures/python_callable.py) verify immediate
failure on non-callables, a single method lookup, argument checking,
captured state, callback lifetimes, snapshots, recovery and aliases on
CPython 3.12 through 3.14. The [PyTorch test](../tests/cli/pyi.rs)
compares direct and saved calls through both Python hosts, including
module hooks and gradients. The [Python guide](../docs/python.md#save-a-checked-python-callable)
also runs on both hosts.
