# RFC 0278 · Accept Python callables in exported Goo function parameters

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Extension modules](0144-python-extensions.md), [Goo callbacks](0167-python-callbacks.md), [Default arguments](0184-python-default-arguments.md), [Saved Python callables](0258-python-callable-ascription.md)

## Problem

The [mixed batch reader](../workloads/byte_predictor/README.md#read-mixed-batches-with-typeddict)
asks a Python callback whether to continue. Its public signature
says `PyObject` and a separate line checks the function type.
Writing that type on the parameter itself currently has different
failures. The extension rejects the signature. Bytecode tries to
index an ordinary Python function as if it were a Goo closure.

## Guide

Save this module as `visits.goo`. A reporter receives the source
and the number of tokens and returns a decision for this batch.

```rust
type Report = (str, int) => bool;

pub fn visit(rows: [int], report: Report) -> int {
  let mut total = 0n;
  for tokens in rows {
    total += tokens;
    if !report("train", tokens) { break; }
  }
  total
}
```

Run `goo build visits.goo -t python -o visits.pyc`. Use a matching
CPython in that directory. To try the extension in a separate
directory, build `visits.so` there with `-t extension`.

```python
import visits

seen = []


def report(source, count):
  seen.append((source, count))
  return count < 4


assert visits.visit([2, 5, 7], report=report) == 7
assert seen == [("train", 2), ("train", 5)]
assert visits.visit([], lambda *_: True) == 0
```

Writing `report("train", true)` in Goo is a type error. In Python,
`visits.visit([], None)` raises `TypeError` before the body runs.
A callable returning `1` where Goo expects `bool` fails when it
returns. Give the callback a boolean result explicitly.

## Rules

- Use the ordinary Goo function type or an alias as a direct
  parameter of a public function. At a Python call boundary, bind
  positional and named arguments as usual. Apply the parameter's
  declared function type to a supplied callable using the same
  checks and conversions as [RFC 0258](0258-python-callable-ascription.md).
  An otherwise portable function needs no Python import.
- Check callability before any default initializer or body effects.
  Preserve `#[python(defaults)]` and its omission marker. A Goo
  default can supply a closure or invoke an earlier supplied
  callback. Do not call the Python object for validation or inspect
  its signature. Keep a strong reference as long as the Goo closure
  is live, including when another closure captures it.
- Invoke Python with positional arguments in the declared order.
  Apply the saved callable's rules to references, containers,
  unions, integers, discarded results and exceptions. Validate
  each successful result. Unsupported parameter or result types
  do not acquire a Python conversion.
- Ordinary Goo calls already pass closures and bypass this adapter.
  Preserve the bytecode target's existing round trip of opaque Goo
  closures returned by the module. Recognize the compiled function
  and capture shape for the expected type, without calling a
  user-supplied object or accepting arbitrary tuples as functions.
  An extension continues to reject unsupported public signatures.
- Emit the additional code only for Python bytecode and extension
  entry points. Leave Wasm, standalone native calls and kernel
  signatures alone. Preserve ordinary function return and container
  rules. To expose a callable back to Python use `PyObject::callback`
  or `PyObject::named_callback`.

## Alternatives and costs

The existing `PyObject` parameter plus a `$` check gives a Goo
function control over exactly when to check a dynamically chosen
object. A direct type makes the contract visible to Goo callers
and gives both Python hosts a common entry check. It costs a
closure per supplied callable and an invocation adapter shared
by parameters of the same type.

## Compatibility

There is no new syntax. Existing dynamic entry points continue to
work. Changing a parameter from `PyObject` to a function type also
changes the static interface for Goo callers. Use a function value
or an explicit `$` check there. A Python caller can keep passing
the same function, method or callable object. Invalid values may
now fail before any batch is consumed.

## Verification

Run the guide on both hosts and check static and runtime errors.
Cover omitted defaults, aliases, branch captures, reentry, saved
Goo closures, exception identity, result checks, GC and unsupported
interfaces. Check portable builds of the same Goo source. Compare
the installed mixed PyTorch client with Python for loader order,
early stop, resumption, hooks, gradients and AdamW updates.

## Open questions

Automatic conversion of returned functions, nested callable types
inside containers and Python function annotation discovery are
separate decisions.

## Decision and evidence

Implemented. A direct function parameter exposes the same checked
call as a [saved Python callable](0258-python-callable-ascription.md).
The [shared adapter](../src/ir/callables.rs) is added at emission
for the [extension](../src/native/extension.rs) and
[bytecode](../src/python/inputs/callables.rs) hosts. Review found
that bytecode already accepted closures returned by Goo itself.
The adapter preserves that path by checking compiled function
identity and capture count first.

The [guide tests](../tests/cli/python_callable.rs) run the examples,
reject a bad argument and exercise the portable program. The
[host tests](../tests/fixtures/callable_inputs.py) cover defaults,
escaping captures, GC, reentry and exceptions. The
[mixed loader comparison](../tests/fixtures/predictor_mixed.py)
checks the same PyTorch tensors, gradients and AdamW updates
across Python and both Goo hosts, including early termination.
