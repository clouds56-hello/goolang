# RFC 0281 · Declare literal Python keys in Goo interfaces

**Status** Proposed
**Opened** 2026-12-21
**Related work** [Views](0266-named-python-views.md), [Item reads](0269-python-item-reads.md), [TypedDict](0271-python-typed-dicts.md), [Dictionary defaults](0272-python-typed-dict-get.md)

## Problem

The [epoch loop](../workloads/causal_epoch/src/metrics.goo) creates
a Python dictionary in Goo. The loop knows that `tokens` is an
integer and `loss` is a float. Callers currently lose both types
because the dictionary has no Python declaration to discover.
A single `getitem` signature cannot describe these two results.
A Python stub alongside the Goo implementation would also have
to be available in each caller's type search path.

## Guide

Declare the keys next to their producer. Use quotes for a key and
an unquoted name for an attribute. A public view carries both kinds
of declaration through ordinary Goo imports.

```rust
use python::builtins as py;

#[pyi]
pub type Report: py::dict {
  "tokens": int;
  "loss": float;
  "run-id": str;
}

fn measure() -> Report {
  py::dict(tokens: 8n, loss: 0.25)$Report
}

fn main() {
  let report = measure();
  let tokens = report["tokens"];
  let loss = report["loss"];
  let label = report.get("run-id", "local");
  println(label.upper(), tokens + 1n, loss);
}
```

Run `goo run main.goo -t python` or `goo run main.goo -t native`.

```text
LOCAL 9 0.25
```

Writing `let loss: int = report["loss"];` fails during checking.
Use `float` or let Goo infer the result. A declaration describes a
successful read. Here `report["run-id"]` would raise Python's
`KeyError` because that key is absent.

## Rules

- Accept `"key": Type;` inside a named `#[pyi] type` or a file-local
  `#[pyi] impl`. Use one ordinary string literal, including its
  escapes. Keep keys separate from attributes, methods and protocol
  names. Report two declarations of the same decoded key on one
  interface with both locations.
- Resolve the result like an [attribute](0265-python-attribute-signatures.md),
  including aliases, `Self` and views declared later. Require a
  supported live type. Use `PyObject` for an intentionally dynamic
  result. Do not snapshot a mutable collection on a read.
- On a single literal subscript, try the named view, then the
  file-local Python class. Within each, prefer the exact key to
  the general `getitem` signature. Existing Python source discovery
  follows explicit signatures. A computed key or unknown spelling
  still uses the general rules. Leave writes, slices, iteration
  and multi-axis indexing alone.
- For Python `builtins.dict`, including a named view or a discovered
  `TypedDict`, use the same key for `get("key")` and
  `get("key", fallback)`. Apply [the existing default rules](0272-python-typed-dict-get.md#rules)
  for absence, integer widths and ambiguous or mutable values.
  Explicit method and attribute signatures take priority. An
  arbitrary class supporting `__getitem__` need not have dictionary
  semantics for a method named `get`.
- Keep the original Python object. A view checks its class, without
  inspecting the keys. Use the existing Python read or method call
  once, check its current result, and preserve Python exceptions.
  The ordinary eager evaluation of a default still applies.
  Checking needs no interpreter, generated schema or runtime import
  for the view. Bytecode and native Python hosts agree. Wasm
  continues to reject Python imports.
- A checked Python union cannot distinguish a live `builtins.dict`
  reference from a Goo dictionary snapshot. Apply the existing
  `TypedDict` ambiguity check to the underlying class, including
  aliases and named views. Plain Goo unions keep their own tags.

## Alternatives and costs

A separate `TypedDict` remains the natural source when a Python
package owns its annotations. A Goo record would replace a live
mapping with copied fields. An explicit `$int` after every read
keeps the reference but repeats the schema at each call site.
Quoted keys use the same lookup syntax as Python dictionary literals
and preserve the distinction between `obj.items` and `obj["items"]`.
Each typed read adds a runtime result check.

## Compatibility

Existing unquoted members keep their meaning. Adding a declaration
can change overload selection or reveal an incorrect field value.
A checked union of a Goo dictionary and an ordinary Python dictionary
reference previously chose the snapshot on both hosts, losing
identity. Such a checked conversion is now rejected. Select the
live class or the snapshot explicitly at that boundary.

## Verification

Run the guide and reject a mismatched read. Exercise scope, package
dependencies, declaration order, recursive views, escaped keys,
overloads, duplicate declarations and unsupported types. Test class
identity, updates, optional values, eager defaults, wrong return
types and exception identity on both Python hosts. Cover the
ambiguous union and check that ordinary tagged unions still work.

## Open questions

Typed writes, required keys and constructing a dictionary from
its declaration are separate decisions.

## Decision and evidence

Awaiting implementation and review.
