# RFC 0262 · Infer calls from Python overloads

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python type sources](0259-python-type-sources.md), [Inherited methods](0260-python-inherited-methods.md), [Python signatures](0257-python-call-signatures.md)

## Problem

Some Python libraries document a single runtime function with
several static signatures. For example, PyTorch's `Module.to`
accepts a device, a tensor or a dtype. All of its overloads return
`Self`. Losing that type makes the rest of a chain dynamic.
Other functions genuinely return different types.

## Guide

Put this `operator.pyi` next to a standalone program. The
implementation comes from the Python standard library.

```python
from typing import overload

@overload
def add(a: int, b: int, /) -> int: ...
@overload
def add(a: str, b: str, /) -> str: ...
```

```rust
use python::operator::add;

fn main() {
  println(add(2, 3) + 1n);
  println(add("goo", "lang").upper());
}
```

```text
6
GOOLANG
```

`let x: int = add("a", "b");` fails because the result is a string.
Use a `str` binding or let Goo infer it.

A call such as `layer.to(x).eval()` can keep the layer's type
when several applicable signatures agree on `Self`.

## Rules

- Recognize consecutive groups of at least two definitions with
  the same name decorated only with `typing.overload` or
  `typing_extensions.overload`, including import aliases. In an
  annotated `.py` module require a plain implementation immediately
  after the group. Its broad signature describes dispatch and
  contributes no extra case. In a `.pyi` file the group stands alone.
  Other duplicate definitions, groups larger than 64 alternatives
  or unsupported decorators keep the operation dynamic.
- Support imported functions, constructors, methods, callable
  instances and inherited declarations. A file-local `#[pyi]`
  signature has priority. Bind `Self` in every alternative.
- For each fixed signature, bind positional and keyword arguments
  using the ordinary Python annotation rules, including positional
  and keyword restrictions and omitted defaults. Discard shapes
  that cannot bind. Use the argument types available without an
  expected result to rule out incompatible signatures. Both Goo
  integer widths can fill Python `int`. Use known subclass and
  re-export relationships for class parameters.
- Unknown or dynamic inputs keep possible alternatives open.
  Unresolved annotations provide no evidence against a candidate.
  Variadic signatures remain possible. Preserve ordinary single
  signature checks for a unique match. If several match, infer
  their shared result only if they agree. Do not use a parameter
  hint from just one of them. A conflicting or empty match stays
  dynamic. A constructor retains its class in every case.
- For arguments with union types, require coverage of every
  combination of their members. A signature may cover several
  combinations. Check at most 64 combinations per call and fall
  back to a dynamic result above that limit. A partial match
  inside a container can conflict with another result but cannot
  establish coverage. In particular, separate `list[int]` and
  `list[str]` cases cannot cover a list of mixed values.
- An expanded call with `*` or `**` keeps Python's binding behavior.
  Without a reliable argument shape, infer only a result shared
  across the whole group. Do not infer from the expected result,
  declaration order or a trial invocation.
- Use the same selection for type previews and checked calls.
  Evaluate the callable and each argument once, in ordinary order.
  Python still dispatches the call. Validate an inferred result at
  the boundary and propagate Python exceptions.

## Alternatives and costs

Taking the first match makes ambiguous calls depend on ordering.
Running dispatch in the compiler would require executing user code.
Keeping an incomplete group dynamic costs some inference and avoids
a false promise about a partial Python interface.

## Compatibility

A formerly dynamic result can gain a type or fail a runtime check.
`PyObject` remains available for dynamic values. Existing fixed
signature diagnostics stay in effect. Both Python hosts use the same
rules. Wasm still rejects Python imports.

## Verification

Run the guide on both hosts. Cover keyword selection, defaults,
partial information, conflicting and missing matches, repeated
declarations, re-exports, inheritance, local signatures, calls with
side effects and bad results. Check PyTorch's overloads and the
existing training workloads.

## Open questions

`Literal` value selection, arbitrary decorators and generic type
variable solving are separate decisions.

## Decision and evidence

Implemented after local discussion and Codex self-review. The
reader limits groups to 64 alternatives and falls back for the
entire group if that limit is exceeded. [Overload tests](../tests/cli/python_overloads.rs)
check the guide, partial and malformed groups, aliases, keyword
binding, argument effects and result checks on both hosts. The
[PyTorch test](../tests/cli/python_types.rs) keeps `Linear` across
both positional and keyword forms of `Module.to`. During review,
[union tests](../tests/cli/python_unions.rs) exposed false matches
on partially covered pairs and mixed lists. They check both fixes
and the limit on combinations.
