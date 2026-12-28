# RFC 0257 · Infer Python calls from `#[pyi]` declarations

**Status** Implemented
**Opened** 2026-12-20
**Related work** [Python class types](0256-python-class-types.md), [bindings](0165-typed-python-bindings.md), [type checks](0255-postfix-type-ascription.md)

## Problem

When a Python library lacks usable type information, spelling
`$Tensor` after every `layer.forward(x)` obscures the model. Goo can
check a signature once at its declaration, use it at call sites
and validate what the Python library returns. The original library
must keep control of dispatch, hooks and defaults.

## Guide

```rust
use python::pathlib::Path;
use python::math;

fn main() {
  let directory = Path("models");
  let file = directory.joinpath("checkpoint.bin");
  println(file.name$str, math::isqrt(81) + 1n);
}

#[pyi]
impl Path {
  fn joinpath(self, part: str) -> Self;
}

#[pyi]
fn math::isqrt(_: int) -> int;
```

```text
checkpoint.bin 10
```

`directory.joinpath(3)` is a static error. `file` has the same class
type as `directory`. With PyTorch, describe only the calls a file
actually makes.

```rust
use python::torch;
use python::torch::Tensor;
use python::torch::nn::Linear;

#[pyi]
impl Linear {
  fn new(in_features: int, out_features: int, bias: bool = ...) -> Self;
  fn forward(self, input: Tensor) -> Tensor;

  #[protocol(call)]
  fn apply(self, input: Tensor) -> Tensor;
}

fn main() {
  let layer = Linear(3, 2, bias: false);
  let x = torch::ones([1, 3])$Tensor;
  let y = layer.forward(x);
  let z = layer(x);
  assert(bool(torch::equal(y, z)));
  z.sum().backward();
  let grad = layer.weight.grad;
  if grad is not None { println(int(grad.numel())); }
}
```

The second program prints `6`. Calling `layer(x)` still goes through
the actual Python callable. Python modules can run hooks there.

### Let Python interpret one input

The value passed to `json.dumps` might be a number, a list or a
dictionary with several kinds of values. Leave `obj` unannotated
and describe the option and the result precisely.

```rust
use python::json;

#[pyi]
fn json::dumps(obj, *, sort_keys: bool = ...) -> str;

fn main() {
  let text = json::dumps({"tags": [], "id": 3}, sort_keys: true);
  println(text);
}
```

```text
{"id": 3, "tags": []}
```

`json::dumps(3, true)` fails during checking. Use
`json::dumps(3, sort_keys: true)` to supply the keyword-only option.

## Rules

- `#[pyi]` introduces a signature for an existing Python callable.
  A free signature uses an imported name or a qualified member.
  A receiver signature belongs to an imported class in a `#[pyi] impl`
  block. To introduce a file-local alias at the same time, write
  `#[pyi] fn root(_: int) -> int = math::isqrt;`. Resolve its target
  through ordinary imports. No other value, Goo method or export is
  introduced. An existing Goo binding such as `fn root(x: float) -> float = math::sqrt;`
  remains a separate way to introduce a named wrapper.
- Collect signatures across their declaring file before checking
  bodies. Match by the full Python path. An alias for the same path
  sees the signature. An unrelated import or an ordinary variable
  shadowing the name retains its own behavior. Each file chooses
  its own signatures. Reject duplicates, bodies, generics, non-Python
  targets and unsupported parameter or result types.
- A class with a stub has a constructor returning that class.
  Optionally specify its arguments with `fn new(...) -> Self;`.
  A method takes `self` first. `Self` expands to the class type.
  `#[protocol(call)]` describes invocation of an instance. Its
  descriptive name does not install a Python attribute. A method
  called `forward` alone implies nothing about invocation.
- Check ordinary calls for arity, argument types and keyword names.
  A parameter without `: Type` accepts the same arguments as a
  dynamic Python call, including [fresh containers](0308-python-container-literals.md).
  Its name and position still matter. Explicit parameter types keep
  their Goo checks, including `PyObject`. An omitted result still
  discards the return value.
- `_` is positional only. A single `*` separator requires at least
  one named parameter after it. Every following parameter is
  keyword-only. An item read always supplies a positional key.
  `= ...` leaves a default to Python. Defaults must trail other
  positional parameters. Required and optional keyword-only
  parameters can appear in any order.
- Preserve omitted arguments, positionals, keyword labels and
  written evaluation order. With dynamic `*` or `**` expansion,
  Python checks the expanded argument list and Goo still checks the
  result. A dynamic reference entering a class parameter receives
  the usual instance check.
- Read the actual callable before evaluating the arguments. Check
  results like a typed Python binding, including class identity,
  exact built-ins and nested containers. A missing return annotation
  discards the result. An explicit `PyObject` accepts any reference.
  Use `PyObject::attempt` to handle a Python exception or failed
  result check.
- An unmentioned member still uses the normal dynamic path. Reading
  a callable as a value retains the Python object. This proposal
  covers direct calls. No Python code runs during checking.

## Alternatives and costs

An explicit postfix check is useful for a one-off result. A Goo
wrapper is useful for a public API. A signature gives repeated
calls their types while preserving the Python call itself. A stale
declaration can reject a valid call or fail when Python returns
another type. Keep the declaration close to its use.

## Compatibility

Existing bindings and dynamic imports keep working. Bytecode and
native Python hosts use the same checks. Wasm rejects the required
Python imports. The unqualified attribute `#[pyi]` is reserved.
Existing macros of that name can use a qualified path.

The revision for NumPy shapes and Polars selectors uses the same
dynamic inputs and keyword checks as discovered Python signatures.
It applies to `#[pyi]` declarations, including named views. A Goo
function bound with `fn name(...) = module::member;` still requires
explicit parameter types and sends its arguments positionally.

## Verification

Run the standard-library guide on both hosts. Check typing without
Python, scope, order, invalid stubs, constructors, missing and
duplicate arguments, default omission, keyword order, evaluation
counts, dynamic fallback and recovery. Run the PyTorch example and
compare gradients and hook behavior against Python.

## Open questions

Reading signatures from a Python package and giving a saved callable
a checked Goo function type are separate extensions.

## Decision and evidence

Implemented after the design discussion and Codex self-review.
The [parser](../src/parser/pyi.rs) and [resolver](../src/resolve/pyi.rs)
keep signatures separate from Goo functions. The
[host tests](../tests/cli/pyi.rs) cover the examples, scope, invalid
calls, declaration errors and Python dispatch. The [Python client](../tests/fixtures/pyi_calls.py)
checks lookup order, default omission, keyword order, dynamic fallback
and wrong results. The focused tests passed with CPython 3.12, 3.13
and 3.14. A real PyTorch forward hook ran once on module invocation
and left direct method calls alone on both Python hosts. Both input
and weight gradients matched. See the [Python guide](../docs/python.md#describe-python-calls-with-pyi).
