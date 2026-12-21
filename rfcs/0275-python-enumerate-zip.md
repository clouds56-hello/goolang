# RFC 0275 · Preserve Python items through enumerate and zip

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Goo enumerate and zip](0030-enumerate-zip.md), [Python iterators](0270-python-iterator-items.md), [Iterable items](0273-python-iterable-items.md), [Cursor calls](0274-python-cursor-calls.md)

## Problem

PyTorch's `named_parameters()` yields a name and a live parameter.
A second stream can hold the gradients from `torch.autograd.grad`.
Pairing them with Python's `zip` and numbering them with `enumerate`
currently loses all three types. Using list conversions to recover
the types changes the point where each source is read.

## Guide

Keep both calls in Python. A fixed tuple records the item type of
each stream, including a nested tuple from an earlier call.

```rust
use python::builtins as py;
use python::collections::abc::Iterable;

fn main() {
  let names = py::list(["alpha", "beta"])$Iterable<str>;
  let scores = py::list([3, 5])$Iterable<int>;
  let pairs = py::zip(names, scores, strict: true);
  for (i, (name, score)) in py::enumerate(pairs, start: 1) {
    println(i, name.upper(), score + 1n);
  }
}
```

```text
1 ALPHA 4
2 BETA 6
```

`let score: int = name;` fails inside the loop. The first stream
supplies a string. If the streams have different lengths, Python
raises `ValueError` when the strict zip reaches the mismatch.

## Rules

- Use the direct imported call rules of [RFC 0274](0274-python-cursor-calls.md#rules).
  Preserve aliases, lexical lookup, local `#[pyi]` declarations
  and source signatures. Stored functions, argument expansion,
  unsupported call shapes and unrelated imports retain their
  previous behavior.
- For `builtins.enumerate` with a known Python source of `T`
  infer `Iterator<(int, T)>`. Accept the iterable and optional
  start in positional order or by their Python names `iterable`
  and `start`. The Python index is a full integer. Let Python
  apply the index protocol to the actual start expression.
- For `builtins.zip`, use one tuple field per positional input
  in argument order. Accept an optional `strict` keyword. Preserve
  a singleton tuple for one input. Use the same Python item type
  as a loop for each known stream. Use `PyObject` for an unknown
  column alongside a typed stream. Keep an entirely unknown zip,
  including `zip()`, dynamic. Avoid guessing a type from a native
  collection's representation or a sample of its contents.
- Nesting these calls or passing the result to `iter`, `next`,
  a view, a loop or a comprehension preserves the same tuple.
  Bound the inferred type using the existing type size limits.
  Overload resolution and execution use the same argument evidence.
- Evaluate the real Python callable and arguments once, in order.
  A constructor can request iterators. Goo makes no extra request.
  Check the returned iterator and each tuple at the point where
  Goo reads it. Preserve object identity, current positions, early
  exits, producer exceptions, ordinary truncation and Python's
  strict length checks. An item consumed by Python while looking
  for a complete tuple stays consumed.
- Both Python hosts use the same rules. Wasm continues to reject
  Python imports. Goo's own `enumerate` and `zip` are unchanged.

## Alternatives and costs

A counter and a series of `next` calls would need an exhaustion
policy and extra code to reproduce strict zip. Using Python's
own adapters preserves those choices. Checking a tuple costs work
proportional to the fields actually delivered to Goo. Dynamic
columns leave some checks to callers until more metadata is known.

## Compatibility

A typed result can select a different overload or expose a stale
annotation. Keep a source dynamic when its item type varies beyond
a supported union. No change to artifact formats is required.

## Verification

Run the guide and a rejected binding. Compare Python and Goo for
exact call order, huge starts, one and many streams, shadowing,
unknown columns, errors, strict mismatches, partial traversal and
resumption. Pair actual PyTorch named parameters with gradients on
both Python hosts before and after replacing an encoder layer.

## Open questions

Inferring Python iterator items from native Goo collection
arguments and supporting further adapters are separate decisions.

## Decision and evidence

Implemented after local discussion and Codex self-review.
The [shared item lookup](../src/resolve/pyi/iteration.rs) handles
loops, cursor calls and each source of an adapter. The checker
leaves the actual calls to Python and requests type evidence only
for arguments affecting the result.

[Guide and client tests](../tests/cli/python_enumerate_zip.rs)
check nested patterns, singleton tuples, aliases, dynamic columns,
stored functions and explicit signatures. The [trace comparison](../tests/fixtures/enumerate_zip.py)
matches CPython's call order, huge indices, strict errors and
remaining inputs. Both hosts ran the [encoder client](../docs/python.md#pair-named-parameters-with-gradients)
with installed PyTorch metadata and the [comparison](../tests/fixtures/torch_iterators.py)
with both discovered and local signatures. All 36 parameter
names, parameter identities and gradient identities matched in
FP32 and FP64 on CPU before and after layer replacement.
