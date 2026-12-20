# RFC 0238 · Explicit defaults for Python keyword callbacks

**Status** Implemented
**Opened** 2026-12-20
**Related work** [keyword callbacks](0219-python-keyword-callbacks.md), [rotary decoder](0220-rotary-decoder.md)

## Problem

A Python client often supplies `input_ids` alone on unpadded
sequences and adds `attention_mask` only for padded batches.
Goo's keyword callbacks currently require every input. Using
`functools.partial` to prefill a keyword can also prevent callers
from passing that same argument positionally.

## Guide

Supply trailing defaults by name when registering the callback.

```rust
use python::PyObject;

fn main() {
  let score = PyObject::named_callback(
    (value: i32, scale: i32, offset: i32) => value * scale + offset,
    offset: 3, scale: 2,
  );
  println(i32(score(7)), i32(score(7, 5)), i32(score(value: 7, offset: 1)));
}
```

```text
17 38 15
```

For a model callback with inputs `input_ids` and `attention_mask`,
write `PyObject::named_callback(f, attention_mask: None)`.
With the installed rotary decoder the following should work.

```python
import inspect
import torch
import rotary_lm

model = rotary_lm.make_decoder(31)
ids = torch.tensor([[2, 5, 7]])
assert inspect.signature(model.forward).parameters["attention_mask"].default is None
torch.testing.assert_close(model(input_ids=ids), model(ids, None))
```

Supplying only `scale: 2` in the first example is an error.
The required `offset` parameter would follow an optional one.

## Rules

- Accept one positional callback target and zero or more named
  values on `PyObject::named_callback`. Keep the target forms
  and public labels of RFC 0219. The defaults must name a contiguous
  suffix of keyword-visible parameters. They can appear in any
  order. Reject duplicates, unknown names, positional-only names
  and dynamic keyword expansion at registration.
- Evaluate the target first, including a bound receiver, then
  the defaults in written order, once each at registration. Use
  the declared Goo type for a checked parameter. A `PyObject`
  parameter accepts any value supported as a Python argument,
  including `None`. Apply ordinary Python argument conversion.
  Defaults are evaluated in the surrounding scope. They cannot
  see future callback inputs.
- Keep the values on that callable. A default Python object keeps
  its identity across calls. Mutable defaults therefore have shared
  state. Register another callback to capture a new set of values.
  A supplied value, including an explicit `None` or `Ellipsis`,
  always takes precedence. Check every argument at invocation with
  the usual callback conversions. Propagate errors and free captures
  when the last reference disappears, including reference cycles.
- A defaulted parameter remains available by position and by name.
  Missing required parameters and unknown or duplicate arguments
  raise Python `TypeError` before the Goo body runs. Report actual
  defaults in `inspect.signature` for supported parameter names.
  Preserve the existing positional-only prefix and hide the receiver,
  closure and any implementation arguments.
- Explicit callback defaults are independent of defaults on a Goo
  declaration. Existing `named_callback(f)` and `callback(f)` calls
  still require all inputs. Public exports using `#[python(defaults)]`
  keep their own call-time initialization rules.
- Let the rotary decoder's `forward` and `forward_hidden` omit
  `attention_mask`. Omission selects the existing unpadded path.
  Explicit masks still undergo the same validation.
- Support both Python hosts on CPython 3.12 through 3.14. Keep
  Python imports unavailable to Wasm.

## Costs and alternatives

Per-registration defaults need storage for captured values.
Signature metadata can have an additional setup cost, especially
for a native callback. Evaluating a default for every omission
would repeat effects and make object identity less predictable.
Implicitly picking up Goo declaration defaults would change
existing Python call signatures and miss inline lambdas.

## Verification

Exercise the examples, introspection, source-order independence,
repeated registration, positional-only prefixes, reentry, cycles,
conditional defaults, exceptions, checked containers and ordinary
callbacks. Verify compiler diagnostics, installed model clients,
training and generation on both hosts. Rerun the portable suites.

## Open questions

Should a separate interface support keyword-only inputs for
tools that inspect a callable signature?

## Decision and evidence

Implemented explicit registration-time defaults on
`PyObject::named_callback`. The [checker](../src/check/python.rs)
validates the named suffix and preserves expression order. The
[bytecode emitter](../src/python/emit.rs) gives each registration
its own function defaults. The [native adapter](../src/native/callbacks.c)
retains real objects in collector-visible state and exposes defaults
on supported signatures. Omission is distinct from an explicit
`None` or `Ellipsis`.

[Compiler cases](../tests/cli/python_keyword_callbacks.rs) and the
[Python client](../tests/fixtures/python_keyword_callbacks.py)
cover both hosts on CPython 3.12–3.14, including reentry, shared
mutable objects, wide signatures, collection and failures. The
[rotary client](../tests/rotary_decoder.py) checked equivalent
unpadded results and gradients with the mask absent and explicitly
`None` on CPU and CUDA. Training, isolated wheel clients and the
reproducible artifact checks passed.
