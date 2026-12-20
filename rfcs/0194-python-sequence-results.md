# RFC 0194 · Checked Python list and tuple results

**Status** Implemented
**Opened** 2026-12-20
**Dictionary revision** [RFC 0199](0199-python-dictionaries.md) extends checked results to dictionaries with string keys.
**Related work** [Typed bindings](0165-typed-python-bindings.md), [recoverable results](0166-python-results.md), [sequence parameters](0189-python-sequence-inputs.md)

## Problem

A tokenizer returns a batch of token IDs. Today a Goo caller has
to retain a `PyObject`, inspect each row and decide whether to
convert each field. Calling `int(value)` accepts `True`, a floating
point number or a string of digits. A typed function should detect
these upstream mistakes before they reach an embedding lookup.

## Guide

Run this program with `goo run rows.goo -t python` or
`goo run rows.goo -t native` on a Python host.

```rust
use python::{json, PyObject};
use python::builtins as py;

fn main() {
  let Result::Ok(batch) = rows("[[10, 13], [99]]") else { return; };
  let (page, offset) = locate(batch[0][1], 4);
  println(page, offset, batch[1][0]);
  println(rows("[[true]]").is_err());
}

fn rows(text: str) -> Result<[[i32]], PyObject> = json::loads;
fn locate(id: i32, width: i32) -> (i32, i32) = py::divmod;
```

```text
3 1 99
true
```

Use `[[1]]` for an integer ID. `[[true]]` yields a `TypeError`
in the `Err` branch. Declaring `[[i32]]` directly lets the exception
propagate. A field declared `PyObject` keeps the original Python
object, for instance a tensor with a gradient history.

## Rules

- Allow `[T]` and fixed tuples as the result of a typed Python
  binding and as the success type of `Result<T, PyObject>`.
  Resolve aliases as usual. Fields may be supported scalars,
  `bytearray`, `None`, `PyObject`, lists and tuples, recursively.
  Reserve `()` for discarding a whole result. Reject unsupported
  members, including mappings and nested `Result`, at compile time.
- Look up the callable and call it once. Require the exact built-in
  `list` for a list and the exact built-in `tuple` with exactly the
  declared length for a tuple. Check elements from left to right.
  Do not invoke overloaded equality, iteration or conversion hooks
  on an object that fails an exact-type check.
- Apply the scalar rules of RFC 0165 at every depth. Require exact
  Python floating point values for `float`. Reject `bool` for both
  integer types. An `i32` must already be in range. Check integer
  magnitudes, UTF-8 text and binary lengths. Limit each materialized
  list to 4,194,304 entries as for Goo list expansion. Check its
  length before converting elements. Overall host memory limits
  still apply.
- A kind or tuple length mismatch raises `TypeError`. Range and
  size errors raise `OverflowError`. Preserve encoding errors,
  exceptions from lookup and invocation, and the recovery boundary
  of RFC 0166. A failed result conversion exposes no partial Goo
  sequence. A surrounding `with` observes an escaping exception
  in the usual way.
- Snapshot each typed list and `bytearray`. Snapshot each occurrence
  independently, including through tuples. Do not mutate the Python
  inputs or returned objects. Preserve opaque `PyObject` fields by
  reference. Do not promise an atomic snapshot across threads or
  nested mutable objects.

## Alternatives and costs

Keeping the Python list by reference would allow later mutation to
invalidate a checked result. Reusing the bytecode parameter rules
would silently wrap large token IDs. Snapshots cost time and memory
proportional to the converted structure. For a large tensor use an
opaque Python reference and the tensor checks to avoid an element
copy. A dynamically shaped or heterogeneous result can keep its
existing `PyObject` binding.

## Compatibility

This accepts additional declarations on CPython bytecode, hosted
native executables and Python extensions. Preserve existing binding
signatures, default arguments, scalar checks, dynamic calls, callback
rules and Python-facing inputs. No new ABI or Python source code.
Wasm continues to reject Python imports.

## Verification

Run the guide and an installed or real workload on both hosts.
Exercise aliases, nested and empty sequences, tuple arity, wide
tuples, type subclasses with hooks, scalar bounds, snapshots,
exception identity and cleanup on conversion failure. Include
CPython 3.12 through 3.14 and both debug and release builds.

## Open questions

Dictionaries, callbacks taking structured parameters and validation
of arbitrary iterables can be considered separately.

## Decision and evidence

Implemented recursive [checking](../src/check/python.rs) and
[bytecode snapshots](../src/python/emit/results.rs). Native
[conversion](../src/native/python.rs) uses the same rooted sequence
construction as extension arguments while keeping strict result
checks. The [tests](../tests/cli/python_bindings.rs) and
[caller](../tests/fixtures/python_sequence_results.py) exercised
nested aliases, snapshots, reference identity, hidden conversion
hooks, 300-field tuples, scalar limits, failure cleanup and recovery
on CPython 3.12, 3.13 and 3.14. A separate boundary run accepted
4,194,304 integer IDs and rejected the next entry on both targets.

The [trainer](../workloads/byte_lm/src/completion.goo) now requests
a row of BPE IDs directly from PyTorch. Its
[checkpoint reader](../workloads/byte_lm/src/inference.goo)
uses a typed list of parameter names. Both paths passed generation
and fresh installation checks with PyTorch on CPU. Raw byte
generation retains its larger prompt limit.
