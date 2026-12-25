# RFC 0307 · Multiple dispatch on values

**Status** Implemented
**Opened** 2026-12-26
**Related work** [Union selection](0007-union-dispatch.md), [uniform calls](0083-uniform-calls.md), [named callbacks](0105-named-callbacks.md), [Python classes](0256-python-class-types.md), [live containers](0306-live-python-containers.md)

## Problem

A function receiving an integer or a string should be able to delegate
to two implementations of the same operation. A model receiving a Python
object should recognize a parameter even if its caller widened it to a
tensor. Selecting one declaration from the static argument types alone
loses information in both cases.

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
The checker reports the missing case at `label(x)`. Add a Boolean
implementation or a generic fallback.

The same mechanism supports a specialized implementation of an
operation. For example, a heap can implement `min` by reading its root.
A general implementation can scan the other inputs it accepts. Both
should honor the same result contract. A name such as `insert` can
also refer to unrelated methods on different receiver types. Only
members of the selected group participate in dispatch.

### Python subclasses

Save the following module as `multi_torch.goo`. With PyTorch installed,
build it with `goo build multi_torch.goo -t python -o multi_torch.pyc`.

```rust
use python::PyObject;
use python::torch::Tensor;
use python::torch::nn::Parameter;

multi fn describe(x: PyObject) -> str { "other" }
multi fn describe(x: Parameter) -> str { "parameter" }
multi fn describe(x: Tensor) -> str { "tensor" }

pub fn both(x: Tensor) -> (str, str) {
  let y: PyObject = x;
  (describe(x), describe(y))
}
```

```python
import torch
import multi_torch

x = torch.ones(2)
assert multi_torch.both(x) == ("tensor", "tensor")
p = torch.nn.Parameter(x)
assert multi_torch.both(p) == ("parameter", "parameter")
```

A custom tensor and its parameter can even share one Python class.
A cache keyed by `type(x)` would return the wrong implementation.
Goo uses the instance protocol on the object and consults the live
class hierarchy when two matching signatures need comparison.

### Normalizing inputs

Group implementations only when the operation needs different behavior.
For `np.add`, the [NumPy example](../docs/python.md#dispatch-on-python-objects)
uses one `array(x)` helper for each operand. An ndarray goes through
unchanged. The fallback calls `np.asarray` explicitly. Those two cases
cover all four combinations of arrays and lists, and an ndarray subclass
can still handle the addition itself.

## Rules

### Lookup and evaluation

- Resolve one operation using receiver priority, lexical scope and
  explicit paths. A Python `x.label()` calls the object's method.
  `x.::label()` selects the visible Goo function. A qualified call
  selects the named module's group. A failed dispatch never restarts
  name lookup.
- Match argument counts, labels and explicit type arguments to the
  declarations. Evaluate every supplied expression once in source order.
  Compare parameters in that same order, including a supplied receiver.
- Select the unique most specific applicable implementation. Perform
  its input checks and representation changes, evaluate its omitted
  defaults in declaration order, then call it. Never call a constructor,
  normalize an input or inspect a collection's contents to try a candidate.

### Specificity

Compare **whole signatures**. One candidate is strictly more specific
when the other accepts every combination it covers and the reverse
fails. Fix known owner and explicit type arguments. Match the remaining
variables symbolically with one substitution for the whole signature.
For example, `(T, T)` is more specific than `(A, B)`. Equivalent
supplied inputs prefer fewer omitted parameters. Neither declaration
order nor the desired result breaks a tie.

For two parameter objects, `(Parameter, Tensor)` and `(Tensor, Parameter)`
are incomparable. Add `(Parameter, Parameter)` to handle their intersection.
A fallback such as `(PyObject, PyObject)` cannot resolve that tie.

### Unions and results

- Check every relevant combination of top-level union members. Reject
  a statically missing or ambiguous combination and name its input types.
  On all three targets the active tags choose the implementation.
  A Python member can require further instance checks.
- When all cases select the same specialization and it accepts the
  unsplit argument, retain a direct call. A common fixed parameter
  accepting the entire union needs no split.
- Join the possible results using the usual flattened union type.
  An implementation ruled out by a guaranteed better match contributes
  no result. For instance, a typed `Tensor` excludes the `PyObject`
  fallback even while `Parameter` remains a possibility.
- The compiler bounds expansion at 256 combinations per call. Narrow
  an input with `is` or `match` before a larger call.

### Live objects

- A class annotation guarantees its existing contract. A more specific
  class may still apply. Test imported classes with `isinstance`.
  Respect known relationships such as `List<int>` widening to
  `Sequence<int>`. Use `issubclass` to compare other matching classes.
  A `.pyi` file supplies static information, never the runtime answer.
- Share each requested instance test per argument position and each
  directed class comparison within one dispatch. Skip checks whose
  candidates have already failed on an earlier operand. Check again
  on the next call. Python hooks can run user code and raise exceptions.
- Exact Python `bool`, `int`, `float`, `complex`, `str`, `bytes` and
  `None` have corresponding Goo cases. An integer's value never supplies
  `i32` width. Exception cases use the original exception and its class.
- Live collection tests check the outer class. A raw list can match
  both `List<int>` and `List<str>`, so those two candidates alone are
  ambiguous. An existing item contract can distinguish them. Use a
  checked handle such as `rows$List<int>` to make the contract explicit.
  Reads retain their normal checks. Named Python views, TypedDict
  declarations and snapshot element types require separate evidence.
- A [shared Goo dictionary](0305-shared-python-dictionaries.md) carries
  its key and value contract in its private Python class. It can reach
  its specific `dict<K, V>` implementation through a compatible `Dict`,
  `Mapping`, `Iterable` or `PyObject` handle. A plain Python dictionary
  never becomes a Goo snapshot during selection.
- With no unique runtime winner, raise `TypeError` before running a
  default or body. `.#try(TypeError)` can capture it. Propagate exceptions
  from the Python hooks themselves.

### Callbacks and generics

A callback still has one full signature including its optional parameters.
With `let f: (i32 | str) => str = label;`, the closure selects an
implementation on each invocation. Capture a bound receiver once.
Apply the same rule to `map` and [contextual callbacks](0134-contextual-callbacks.md).
Their result can be inferred from the possible calls.

A bare generic `T` supplies no runtime type discriminator. Inside
`fn show<T>(x: T) -> str { label(x) }` the visible group must accept
`T` itself. A generic fallback handles that call. Write
`fn show<T>(x: T, using label: (T) => str) -> str { label(x) }` to
let the caller supply the operation for its input type. This preserves
caller scope and works for unboxed values, unions and live Python inputs.

## Alternatives and costs

A match at every use duplicates selection logic. Picking the first
match would make reordering files observable. A hidden conversion search
could allocate large arrays, invoke Python hooks or discard subclass
behavior before choosing an implementation. Keep conversions visible
inside the winning implementation. Additional conversion and specialization
attributes are deferred.

Union expansion can increase code size. With many Python candidates,
signature comparisons can grow quadratically. The compiler eliminates
known losers, shares live tests within the call and uses a single branch
for a specialization with a guaranteed fallback.

## Compatibility

Widening a value to a union, a base class or `PyObject` can now reach a
more specific implementation. A dynamic call can also report a previously
hidden ambiguity. Ordinary functions retain their existing call contracts.
Python class checks require a CPython host. Portable calls using only
Goo values remain available on Wasm.

## Verification

Run the [conformance cases](../tests/conformance/multi.rs) for direct
and saved calls, defaults, result joins, generic forwarding and diagnostics.
The [host clients](../tests/cli/python_multi.rs) check both CPython
backends, with optional tests for NumPy and PyTorch. The [order suite](../tests/order.rs)
compares artifacts after reversing declarations and files.

## Decision and evidence

Implemented. [HIR](0296-typed-hir.md) records one target or the possible
declarations with their generic arguments. [MIR](0303-ssa-mir.md) exposes
the guards, calls and typed join. Inspect the
[playground program](../site/examples/dispatch.goo) with `goo hir`
and `goo mir` to follow the same call through both stages.
