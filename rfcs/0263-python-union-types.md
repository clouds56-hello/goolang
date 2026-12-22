# RFC 0263 · Check Python optionals and unions

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Union dispatch](0007-union-dispatch.md), [Python extensions](0144-python-extensions.md), [Python callbacks](0167-python-callbacks.md), [Python types](0259-python-type-sources.md), [Overloads](0262-python-overloads.md)

## Problem

A Python method can return a tensor or `None`. A training loop
needs to test that value before reading its shape or using it for
an update. Goo already has unions and narrowing. The Python
boundary needs to recognize which member arrived, keep the
object and send the original kind of value back.

## Guide

Save this `re.pyi` beside a standalone Goo program. Python's regular
expression library supplies the implementation.

```python
from typing import Optional

class Match:
  def group(self) -> str: ...

def search(pattern: str, string: str) -> Optional[Match]: ...
```

```rust
use python::re;

fn token(text: str) -> str {
  let found = re::search("[a-z]+", text);
  if found is None { return "-"; }
  found.group().upper()
}

fn main() {
  println(token("123abc"), token("123"));
}
```

```text
ABC -
```

`found` has type `re.Match | None`. After the early return, Goo
knows `found` is a match. Calling `found.group()` before the guard
is an error. A dynamic call can request the same check inline with
`value$(Match | None)` when `Match` is in scope.

## Rules

- Read Python `Optional[T]` as `T | None` and `Union[A, B]` as
  `A | B`. Recognize `typing` and `typing_extensions` spellings
  through imports. Read `A | B` expressions, including quoted
  annotations. Flatten nested unions, combine duplicates and use
  Goo's normal type and tag order. Preserve `Self` and the existing
  limits on annotation depth and expanded types.
- Support combinations of checked scalars, `bytearray`, imported
  classes, lists, fixed tuples and dictionaries with string keys.
  Apply the same rules inside supported containers. A field read
  still needs every alternative to be safe for a live attribute.
  A union input can accept a known member, a compatible narrower
  union or a dynamic Python argument. Apply the usual Python
  argument rules, including both Goo integer widths for `int`.
  When the target includes a class, validate dynamic arguments,
  subclasses and re-exports at runtime. Inspect only the active
  member of a narrower union. Pass the original Python object,
  so a mutable argument retains its identity.
- A checked union needs distinguishable members. Allow
  `PyObject?` by selecting `None` first and retaining any other object
  by identity. Exclude other direct `PyObject` alternatives,
  `i32 | int`, and multiple members with
  the same outer container kind. An unresolved or unsupported arm
  leaves the entire inferred position dynamic. An explicit check
  for an unsupported combination is an error. Ordinary Goo unions
  keep their language rules.
- Match an exact Python built-in kind first. In particular `bool`
  and `int` are distinct. Validate the chosen contents with the
  existing conversion, size and range rules. Otherwise check the
  imported classes with Python's instance protocol. Require exactly
  one matching class. A missing or ambiguous match raises
  `TypeError`. Propagate exceptions from the protocol itself. Check
  each class at most once. Never retry a failed content conversion
  as another member.
- Evaluate each expression once. Inside Goo use a normal tagged
  union. At a Python call, return, assignment, callback or supported
  export, pass the active payload using its usual conversion. Python
  sees a plain object, including the original class instance or
  `None`. Keep tags inside Goo, including for nested unions.
- Use these rules for inferred signatures, `#[pyi]` declarations,
  checked bindings and ascriptions. For overloads consider all
  possible members before inferring a result. Existing `is` guards
  and patterns narrow a checked result without another Python call.

## Alternatives and costs

An extra optional wrapper would require different syntax for the
same test. Inspecting container elements to choose an arm cannot
disambiguate an empty list. Picking the first matching class would
depend on type order and could change the meaning of a union when
an alias changes. Checking class alternatives can invoke user code.
Keep ordinary exact-kind tests first.

## Compatibility

Formerly dynamic values can require a guard or fail a runtime
check. Python callers of bytecode exports with supported unions
now pass and receive plain values. The same signatures become
available in native extensions. Portable Goo calls continue using
the existing representation. Wasm still rejects Python imports.

## Verification

Run the guide and a negative example. Test class and scalar arms,
overlap, unknown annotations, nested containers, narrowing, input
and result checks, defaults, callbacks, identity and error recovery
on both Python hosts. Verify a real PyTorch value and its gradients.
Check existing workloads and portable targets.

## Open questions

Literal types, generic aliases and element-based selection between
two containers of the same kind need separate rules.

## Decision and evidence

Implemented after local discussion and Codex self-review. Exact
kinds and unique class matches give both Python hosts the same
discriminator. [Tests](../tests/cli/python_unions.rs) exercise the
guide, checked ascriptions, class protocol errors, ambiguity and
dynamic fallback. A [Python client](../tests/fixtures/python_unions.py)
checks public arguments and results, callbacks, expansion, container
snapshots and object identity. The [PyTorch comparison](../tests/cli/python_types.rs)
checks an optional weight against the original tensor, loss and gradients.
Review also found that optional parameters could bypass the
instance check. Regression tests use deliberately stale class
definitions and confirm the function sees only valid inputs.
