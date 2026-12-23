# RFC 0259 · Infer Python calls from stubs and annotated modules

**Status** Implemented
**Opened** 2026-12-20
**Related work** [class types](0256-python-class-types.md), [Python call signatures](0257-python-call-signatures.md), [saved callables](0258-python-callable-ascription.md)

## Problem

A Python package can already say that `Linear.forward` takes a
`Tensor` and returns a `Tensor`. Repeating that signature in every
Goo file costs time and makes upgrades harder. Checking a project
must also work without importing the library, running its build
scripts or even selecting a Python interpreter.

## Guide

Put this small `math.pyi` beside `main.goo`. The standard library
provides the implementation at runtime.

```python
def isqrt(n: int, /) -> int: ...
```

```rust
use python::math;

fn main() {
  let root = math::isqrt(81);
  println(root + 1n);
}
```

```text
10
```

`math::isqrt(n: 81)` fails during checking because `/` makes `n`
positional only. Pass `81` positionally as above.

For an existing project, list the directories that contain the
Python modules in `Goo.toml`. This example also reads annotations
from an installed library in a local virtual environment.

```toml
[python]
type_paths = ["stubs", ".venv/lib/python3.14/site-packages"]
```

With a PyTorch installation that exports the annotated `Linear`
class, Goo can now check `layer.forward(x)` directly.

```rust
use python::torch;
use python::torch::Tensor;
use python::torch::nn::Linear;

fn main() {
  let layer = Linear(3, 2, bias: false);
  let x = torch::ones([1, 3])$Tensor;
  let y = layer.forward(x);
  y.sum().backward();
  let grad = layer.weight.grad;
  if grad is not None { println(grad.numel()); }
}
```

This prints `6`. `layer(x)` still invokes the Python module, with
its normal hooks. A `forward` annotation alone gives no signature
for calling the instance.

## Rules

- Resolve a Python name through ordinary Goo imports first. Names
  stay lexical. Use the package of the call site for discovery,
  including in a local dependency. The defaults are `stubs/`,
  the package directory and `src/`, in order. For a standalone
  source use its directory as the package directory. In-memory
  packages have no implicit filesystem search.
- `[python].type_paths` replaces the defaults. Resolve relative
  paths beside that package's `Goo.toml`. Accept absolute paths,
  reject empty path strings and allow `[]` to disable discovery.
  These are compiler inputs only. The compiler never queries an
  interpreter, imports a module or changes the runtime search path.
- For each requested module use the first matching root. In that
  root prefer a package `__init__.pyi` or module `.pyi`, followed
  by the corresponding stub under `name-stubs/`, then inline
  annotations in `__init__.py` or `.py`. A stub describes the whole
  module. Look up dotted names, direct imports, aliases, relative
  re-exports and unambiguous star re-exports. Respect literal
  `__all__` lists for star exports. Bound the work on cycles and
  large inputs. Missing, unreadable and unparseable sources supply
  no signature.
- A Goo `#[pyi]` signature takes precedence for the operation it
  describes in that file. A class declaration with no `new` can
  still use the source constructor signature. A missing method
  can still use its Python annotation.
- Infer a constructor's class from a class definition. Use
  `__init__` for its parameters where available. Read directly
  declared instance methods, including `__call__`, with the
  receiver bound. Keep the public import path for the class and
  its `Self` results. Read ordinary annotated functions. Skip
  ambiguous overloads and unsupported decorators. Never assume
  an identifier names a class from its capitalization.
- Recognize quoted annotations, Python built-in scalars, `None`,
  `bytearray`, fixed tuples, resolvable classes and
  [live lists, dictionaries and sets](0306-live-python-containers.md).
  Leave unknown annotations, `Any` and
  unsupported unions dynamic. An unknown argument accepts any
  value that can cross the Python boundary. An unknown result
  stays a `PyObject`. Unsupported container shapes stay dynamic
  as a whole.
- A Python `int` input accepts Goo `int` and `i32`. A dynamic
  reference can pass directly to a Python parameter, keeping its
  identity even when the annotation names a mutable container.
  For an annotated class input, check a dynamic object, a known
  subclass or a re-export of the same class at runtime. Use simple
  named bases only for this test. Unrelated known classes still
  require an explicit check. These rules leave Goo assignments and
  Goo `#[pyi]` parameter declarations unchanged.
- For fixed argument lists enforce positional-only and keyword-only
  parameters, names and omitted defaults. Point callers to the
  defining type file for arity, keyword and type mismatches.
  For variadic signatures or expanded calls let Python bind arguments.
  Preserve source
  evaluation order and validate known results on both Python
  hosts as in RFC 0257. An incorrect result can be caught with
  `PyObject::attempt`. Reading a function as a value keeps the
  Python object.

## Alternatives and costs

Inspecting live Python objects during a build would run dependency
code, require Python even for checking and make interpreter selection
part of name resolution. Reading source with a Rust parser adds
compile time and dependencies. Looking up only requested modules
and caching results for a single compilation limits that cost.
Explicit declarations and postfix checks remain useful for dynamic
APIs and signatures beyond the supported subset.

## Compatibility

Existing dynamic calls may acquire argument diagnostics and result
checks when metadata is present. Keep type inputs aligned with the
runtime library, supply a local `#[pyi]` signature or set
`type_paths = []` to keep the earlier behavior. Type inputs do not
declare wheel dependencies or ship Python source. Bytecode and native
Python hosts share the same checks. Wasm still rejects Python imports.

## Verification

Run both examples. Verify discovery precedence, isolated package
roots, scope, argument order, re-exports, forward references,
untyped arguments, unsupported and malformed metadata, invalid
calls, runtime errors and compilation without executing Python.
Use a real PyTorch installation to check inferred types, forward
hooks and exact gradients on both Python hosts.

## Open questions

Overload selection, inherited methods, code generated by decorators
and environment discovery are possible extensions.

## Decision and evidence

Implemented after the local design discussion and Codex self-review.
Keeping [file-local declarations](../src/resolve/pyi.rs) and
[source lookup](../src/resolve/pyi/sources.rs) separate lets a caller
fill gaps in an existing interface. The [reader](../src/resolve/pyi/reader.rs)
parses Python syntax in Rust without running the module.

The [test suite](../tests/cli/python_types.rs) checks both examples,
package and file scope, separate stub packages, aliases, class
identity, fallback, diagnostics, hook order, wheel reproducibility
and a module-level side effect that must wait until execution.
It also runs the [same client](../tests/fixtures/pyi_calls.py)
with [a Python stub](../tests/fixtures/pyi_support.pyi) and Goo
declarations. The [PyTorch client](../tests/fixtures/linear_hooks.py)
verified exact gradients and hooks on both Python hosts.

Checking existing model code exposed three useful cases. A layer
width already held in `i32` reaches Python as an integer. A dynamic
attribute such as `device.type` can pass through unchanged. A
`TransformerEncoderLayer` can satisfy a `Module` parameter. The
argument rules now cover those cases while preserving the explicit
Goo type rules. The [epoch](../tests/causal_epoch.py),
[decoder](../tests/rotary_decoder.py) and [byte model](../tests/byte_lm.py)
reference clients passed with installed PyTorch annotations on
both hosts. See the [Python guide](../docs/python.md#read-python-type-information).
