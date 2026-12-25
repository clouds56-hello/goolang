# RFC 0307 · Multiple dispatch on values

**Status** Draft
**Opened** 2026-12-26
**Related work** [Union selection](0007-union-dispatch.md), [uniform calls](0083-uniform-calls.md), [Python class types](0256-python-class-types.md), [shared dictionaries](0305-shared-python-dictionaries.md)

## Problem

A function receiving an integer or a string should be able to delegate
to two implementations of the same operation. A model receiving a Python
object should recognize a tensor even if its caller dropped the annotation.
The old checker committed to one declaration before it knew the value.

## Guide

```rust
multi fn label(n: i32) -> str { f"number {n}" }
multi fn label(s: str) -> str { f"text {s}" }

fn describe(x: i32 | str) -> str { label(x) }

fn main() {
  println(describe(7));
  println(describe("red"));
}
```

```text
number 7
text red
```

Changing the input to `i32 | str | bool` leaves `bool` uncovered.
Add a Boolean implementation or a generic fallback.

## Rules

- Resolve the operation in scope first. Receiver priority, explicit
  selectors and module boundaries still apply. Dispatch within that group.
- Evaluate supplied arguments once in source order. Match labels, arity
  and explicit type arguments. Use all supplied arguments to find the
  most specific applicable signature. Only the winner evaluates defaults.
- For a union, check each possible combination. Use tags to choose among
  direct calls at runtime. Join different result types in a union.
- For Python objects, check the object itself against eligible classes.
  Account for inheritance and custom instance tests. A `PyObject` overload
  can handle unmatched objects. Report missing and ambiguous runtime
  choices as `TypeError`. Preserve exceptions from Python hooks.
- Keep conversion in the selected function. Never try a conversion to
  decide if a candidate fits. Never sample the first element of a Python
  container to guess its item type.

## Alternatives and costs

Requiring an explicit match at every call duplicates the same logic.
Calling the first declaration that accepts a value would make reordering
files change behavior. Checking Python classes may execute user code.
Two objects of one class can answer differently to an instance test.

## Compatibility

Existing overloads that distinguish a dynamic object from a specific
class can now reach the specific implementation through either annotation.
Single ordinary functions keep their existing call contracts.

## Verification

Exercise union coverage, multiple arguments, generic signatures, defaults,
effects and result types on all three targets. Check class specificity,
identity, live containers and catchable failures on both Python hosts.
Inspect the typed tree and SSA branches.

## Decision and evidence

The design follows the discussion of operation lookup, dispatch,
normalization and specialization. Explicit conversion remains available
inside a function. New conversion and specialization attributes are deferred.
