# Using Python and Goo together

Goo can be the caller or the library. Keep a Python workspace, its
environment and its packages while moving code into Goo one module at a
time. The compiler can write bytecode directly or compile a
[native executable that hosts CPython](native.md#host-python-in-a-native-executable).
Package imports run when the result loads. Goo can
[read Python type information](#read-python-type-information)
while checking your project.

## Call a Python library

Save this program as `counts.goo`.

```rust
use python::collections::Counter;
use python::json;

fn frequency(counts: Counter, word: str) -> int {
  counts[word]$int
}

fn main() {
  let counts = Counter(["red", "red", "blue"])$Counter;
  counts.update(["blue", "red"]);
  println(frequency(counts, "red"));
  println(str(json::dumps(counts, sort_keys: true)));
}
```

```text
3
{"blue": 2, "red": 3}
```

```sh
goo check counts.goo
goo run counts.goo
goo build counts.goo -o counts.pyc
python3 counts.pyc
goo run counts.goo -t native
```

The default target is `python` and the default bytecode version is 3.14.
Match the interpreter with
`--python-version 3.12`, `3.13` or `3.14`. Set `GOO_PYTHON` to the
interpreter in a virtual environment. To import a project that has not
been installed, put its source directory on `PYTHONPATH`.

```sh
GOO_PYTHON=.venv/bin/python PYTHONPATH=src goo run app.goo
```

On the bytecode target a program with Python imports or unannotated
function parameters runs with `-P`
under `goo run` and `goo test`.
The generated file's temporary directory stays off the default search
path. Installed packages and the interpreter's configured paths are
available. Only load modules you trust. Portable programs keep `-I -S`.

## Use NumPy and Polars

The [NumPy and Polars example](../examples/numpy_polars.goo) imports
NumPy as `np` and Polars as `pl`. It
passes tuples like `("tiny", 128, 0.5)` to `pl::DataFrame`. With
`orient: "row"` and a list of column names, Polars infers a separate
type for each column. The second report builds a frame directly from
[a dictionary of columns](#build-containers-at-a-python-call).

From the repository root, use an environment with both packages or
create one with `uv`. Set `GOO_PYTHON` to the environment's interpreter.

```sh
uv venv --python 3.14 target/numpy_polars
export GOO_PYTHON="$PWD/target/numpy_polars/bin/python"
uv pip install --python "$GOO_PYTHON" numpy polars
goo run examples/numpy_polars.goo
goo test examples/numpy_polars.goo
```

The program prints two reports.

```text
model batches median_tokens_per_second
base 1 64.0
tiny 2 176.0
name distance
ash 2.0
willow 2.0
oak 5.0
```

`throughput` keeps rows with a positive duration and a nonnegative
token count. Both must be present and finite. A zero count contributes
a rate of zero. The function calls `.to_numpy()` on each column, divides
in `float64` and adds the rates back with `pl::Series`. Polars groups
finite rates by model. NumPy's error settings still apply to the division.
The two `tiny` batches ran at 256 and 96 tokens per second,
so their median is 176.

`rank_by_distance` computes each coordinate difference separately.
For an integer column and a NumPy integer coordinate, Polars subtracts
in `Int128`. That leaves room for a negative offset from an unsigned
coordinate and keeps adjacent 64-bit integers distinct. Other inputs
use `np::subtract` in `float64`. NumPy computes distances with
`np::hypot(dx, dy)`. Polars sorts by distance and then by name,
putting `ash` before `willow`.

The first report uses `.iter_rows()$Iterator<(str, int, float)>`.
For the second report, Polars builds a Python list of three rows.
Goo checks each tuple when the loop reaches it.

```rust
let rows = ranked.head(3).rows()$List<(str, float)>;
for (name, distance) in rows {
  println(name, distance);
}
```

The loop already has a `str` and a `float`. The [live list](#read-live-python-containers)
keeps the Python object returned by `rows()`.

Python callers pass and receive `pl::DataFrame` objects. The query
must be a one-dimensional `np::ndarray` with two coordinates. The
array type checks the Python class. The function checks its shape
before NumPy can broadcast a single coordinate across both axes.
Goo callers can propagate the `Result` with `!`. Python callers get
a `ValueError` for an invalid shape. Converting between Polars and
NumPy can copy data.

To use these functions in a Python project, build the module and its
[type declarations](#generate-type-declarations-for-python-callers).

```sh
goo build examples/numpy_polars.goo -o target/numpy_polars.pyc
goo build examples/numpy_polars.goo -t pyi -o target/numpy_polars.pyi
PYTHONPATH=target "$GOO_PYTHON" -c 'from numpy_polars import throughput, rank_by_distance'
```

For `-t native`, use [matching CPython development files](native.md#host-python-in-a-native-executable)
and set `GOO_PYTHON_CONFIG` if your default `python3-config` belongs to
another interpreter.

### Calibrate scores in a lazy Polars query

A model can produce raw scores that need to be mapped to confidence
levels. Save this as `calibration.goo`. The two `multi fn` declarations
let the caller supply a data frame or an existing query. Polars can
keep a file scan lazy until the caller collects the result.

```rust
use python::{numpy as np, polars as pl, PyObject};

multi fn to_lazy(x: pl::DataFrame) -> pl::LazyFrame { x.lazy() }
multi fn to_lazy(x: pl::LazyFrame) -> pl::LazyFrame { x }

pub fn calibrate(data, knots: np::ndarray, levels: np::ndarray) -> pl::LazyFrame {
  let interpolate = PyObject::callback((scores: pl::Series) => {
    let values = np::interp(scores.to_numpy(), knots, levels);
    pl::Series(values, nan_to_null: true)$pl::Series
  });
  let confidence = pl::col("score").map_batches(
    interpolate, return_dtype: pl::Float64, is_elementwise: true,
  );
  to_lazy(data).with_columns(confidence.alias("confidence"))
}
```

Build with `goo build calibration.goo -t python -o calibration.pyc`
or `goo build calibration.goo -t extension -o calibration.so`. In Python,
supply increasing score knots and one confidence level per knot.

```python
import numpy as np
import polars as pl
from calibration import calibrate

scores = pl.DataFrame({"score": [-1.0, 0.0, None, 4.0]})
knots = np.array([-2.0, 0.0, 2.0])
levels = np.array([0.1, 0.5, 0.9])
plan = calibrate(scores.lazy(), knots, levels)
values = plan.collect()["confidence"].to_list()
assert values[2] is None
np.testing.assert_allclose(values[:2] + values[3:], [0.3, 0.5, 0.9])
```

Polars calls the [Goo callback](#pass-a-goo-callback-to-python) on
batches of scores. Each score is independent, so Polars can divide
the work across batches. NumPy interpolates between knots and uses
the endpoint levels outside the range. Missing scores and NaNs give
null confidence values. The plan retains the original NumPy arrays.
Changing a level before `collect()` changes the result.

### Use the NumPy and Polars bindings

The [NumPy](../packages/numpy/README.md) and
[Polars](../packages/polars/README.md) packages describe common operations
in Goo. They call the installed libraries. Use the same interpreter as
above to run the [batch fit example](../examples/batch_fit/src/fit.goo).

```sh
goo run examples/batch_fit -t python
goo test examples/batch_fit -t python
```

To use the bindings in your own package, add both paths to its
`Goo.toml`. Adjust them relative to your manifest. These paths work
for a package under `examples/`.

```toml
[dependencies]
numpy = { path = "../../packages/numpy" }
polars = { path = "../../packages/polars" }
```

The following program makes a two-column design matrix. Each row
starts with a one for the intercept and ends with the token count.

```rust
use mod numpy::arrays as np;
use mod polars::frames as pl;

fn main() {
  let batches = pl::frame({"model": ["base", "tiny"], "tokens": [128, 96]});
  let counts = batches["tokens"].to_numpy(allow_copy: false);
  let design = np::column_stack([np::ones(counts.size), counts]);
  println(design.shape[0], design.shape[1]);
}
```

```text
2 2
```

Goo infers `pl::DataFrame`, `pl::Series` and `np::Array` across the
two packages. `allow_copy: false` asks Polars to fail if it cannot
share the column buffer. NumPy allocates the new design matrix.
The view types check Python classes and member results. They leave
array dimensions, element types and table schemas to the libraries.

To use a view with an existing Python object, write `obj$np::Array`.
Use `np::asarray(obj)` when you want NumPy to convert it. For a call
outside a view's signatures, import `use python::polars as raw;` and
write `let frame: raw::DataFrame = batches;`. Now `frame[0]` uses
Polars' integer indexing on the same object. The binding's single-key
subscript expects a column name.

For the common subset, [switch the two package paths](../packages/standalone/README.md#switch-an-existing-application)
to run the same Goo fit without Python. The standalone implementation
also exposes [optional PyO3 modules](../packages/standalone/README.md#try-unchanged-python-imports)
for testing existing Python clients with local `numpy` and `polars`
imports. Run that experiment in a separate process. The modules lack
NumPy's binary API.

### Write a custom binding

This section binds a Python callable. To link a C ABI symbol from
Rust or C++, see [native bindings](native.md#call-rust-or-c-from-goo).
The [native statistics example](native.md#run-native-polars-and-numpy)
uses both Rust Polars and NumPy's C API.

This standalone file binds NumPy's `eye` and describes two members
of its result. You can put the declarations in a library and import
`eye` and `Array` from another Goo package.

```rust
use python::numpy as raw;

#[pyi]
pub type Array: raw::ndarray {
  size: int;
  fn reshape(self, _, *, order: str = ...) -> Self;
}

pub fn eye(n: int) -> Array = raw::eye;

fn main() {
  let flat = eye(3).reshape(-1, order: "F");
  println(flat.size);
}
```

```text
9
```

The [function binding](#declare-a-typed-python-function) sends `n`
positionally to Python. The [named view](#give-a-python-object-a-named-view)
travels with the result. In `reshape`, `_` takes one positional
shape that Python interprets, `*` makes `order` keyword-only and
`= ...` preserves NumPy's default. A call such as `eye("3")` fails
during checking. An invalid reshape can raise a Python `ValueError`.
See [RFC 0309](../rfcs/0309-numpy-polars-bindings.md) for the larger
example and the limits of the supplied signatures.

## Accelerate wrapping addition

Goo compiles `a + b` on two `i32` values to a private operation in the
Python module. Installing the optional [PyO3 runtime](../python_runtime/)
in the caller's environment accelerates this operation. The source and
the generated `.pyc` are the same with or without the extension.

```rust
pub fn increment(x: i32, step: i32) -> i32 {
  x + step
}
```

From the repository root, use a Python environment with CPython 3.12,
3.13 or 3.14 and a Rust toolchain. Save the example as `words.goo`.
Match `--python-version` to the interpreter.

```sh
python -m pip install ./python_runtime
goo build words.goo -t python --python-version 3.14 -o words.pyc
python -c 'import words; print(words.increment(2147483647, 1))'
```

This prints `-2147483648`. The module looks up `_goo_runtime.add_i32`
once during initialization. If the extension is absent, a bytecode
implementation handles the same wrapping rule. Import errors inside an
installed extension remain visible. The isolated `-I -S` mode described
above uses the fallback. Run the compiled module in the environment with
the extension to use it for a portable package.

Both implementations require exact Python integers at the public entry
point and preserve the low 32 bits of wide inputs. Python dispatch and
Goo `int` keep their own addition rules. See [RFC 0295](../rfcs/0295-python-i32-addition.md).

## Start without annotations

Suppose a Python project uses the same `add` function for numbers,
lists and tensors. Move the body to `ops.goo` and keep the Python
callers. A simple parameter name without a type accepts a live Python
object. Write a type on an individual parameter when you know its
contract, as `repeat` does for `count`.

```rust
pub fn add(a, b) { a + b }

#[python(defaults)]
pub fn repeat(value, count: int = 2n) { value * count }
```

Run `goo build ops.goo -t python -o ops.pyc`, then try the following
in a matching Python interpreter in the same directory.

```python
import ops

assert ops.add(20, 22) == 42
assert ops.add(b=[2], a=[1]) == [1, 2]
assert ops.repeat("go") == "gogo"
assert ops.repeat("go", count=3) == "gogogo"
```

Python chooses the operator on each call, including a class's
`__add__` or `__radd__`. Passing `True` as `count` raises `TypeError`
because Goo `int` requires an exact Python integer. The default
expression alone never fixes a parameter's type.

With at least one unannotated parameter, omitting `-> T` gives a
Python result. A trailing expression or `return value;` supplies it.
A bare `return;` or falling off the end gives Python `None`.
Inside Goo, `add(20, 22)` has type `PyObject`. Use `add(20, 22)$int`
to [check the result](#check-a-single-result). Writing `-> int`
requires the body to produce a Goo integer. When every input has a
type, leaving out `-> T` normally means `()`.

In both cases, a body that uses [postfix `!`](language.md#propagating-a-failure)
without a result annotation infers a Goo `Result`. This includes an
unannotated Python callback passed to a checked binding. Python callers
receive [the success value or an exception](#return-a-checked-error-to-python).

Python lists, dictionaries, tensors and other objects keep their
identity when passed through these parameters. For example,
`fn record(d, key, value) { d[key] = value; }` updates the caller's
Python dictionary. At an omitted parameter or result, both hosts
keep a directly passed [shared Goo dictionary](#share-a-goo-dictionary-with-python)
live. They copy other mutable Goo collections, including their nested
Goo containers, and keep any Python objects inside.
A written `PyObject` still requires a Python reference
from a Goo caller. To spell that type, import `python::PyObject`.

Saving `let op = add;` preserves the omitted input types, so `op(1, 2)`
works. A callback with a written `PyObject` input can use an unannotated
function directly. For example, `fn echo(x) { x }` works with
`objects.map(echo)` on a Goo list of Python objects. For a list of
Goo integers use `numbers.map(n => echo(n))` so each call passes an
integer to Python.

This syntax works on ordinary functions and methods. A package with
such a parameter needs CPython even if no module is imported. Use a
[native extension](#compile-a-python-extension) to call it from Python
or `-t native` to run an application. For portable integer addition,
write `fn add(a: int, b: int) -> int { a + b }` and check the package
with `goo check -t wasm`. See [RFC 0284](../rfcs/0284-unannotated-python-functions.md).

## Build containers at a Python call

Write a list or dictionary directly in the argument to create a Python
container. Polars can infer a string column, a numeric column and a
column with missing values independently.

```rust
use python::polars as pl;

fn readings() -> pl::DataFrame {
  pl::DataFrame({
    "site": ["east", "west"],
    "samples": [2, 4],
    "mean": [1.5, None],
  })
}
```

Inside a dynamic Python argument, `[]` and `{}` are empty Python
containers. `None` and `()` both supply Python `None`. These rules
also apply inside nested literals and at omitted Goo parameter and
result types. A Python annotation such as `dict[str, Any]` lets the
values vary and still checks each key.

Writing `let columns = {"site": ["east"], "samples": [2]};` asks for
a Goo dictionary with one value type. Those two lists have different
types, so the binding fails. If you want to reuse the columns, import
`python::builtins as py` and keep the result of
`py::dict(site: ["east"], samples: [2])`.

Python objects inside a fresh container keep their identity. Stored
Goo lists inside it are copied. An eligible [shared Goo dictionary](#share-a-goo-dictionary-with-python)
passed inside a fresh argument to a Python function stays live.
See [RFC 0308](../rfcs/0308-python-container-literals.md) for the
rules at omitted annotations.

## Imports and values

| Goo expression or declaration | Meaning |
| --- | --- |
| `use python::math as m;` | Bind a Python module |
| `use python::torch::nn;` | Select `nn` from `torch` |
| `use python::math::{sin, cos};` | Import two members into lexical scope |
| `use python::torch::Tensor;` | Import a Python value and use it as a [checked instance type](#use-an-imported-class) |
| `use python::PyObject as Object;` | Give the opaque object type a local spelling |
| `use python::{List, Dict, Set};` | Import [live Python container types](#read-live-python-containers) |
| `m::sqrt(9)` | Read a member of the imported object and call it |
| `obj.field`, `obj[key]` | Perform Python attribute and subscript lookup |
| `"loss": float;` | [Declare a literal key in a Goo view](#declare-python-keys-in-goo) |
| `batch["source"]` | [Read a field from a Python `TypedDict`](#read-a-python-typeddict) |
| `rows: Sequence<int>` | [Read a live Python sequence](#read-a-live-python-sequence) one item at a time |
| `ids[.., 1..]` | [Pass a slice or tuple of keys to Python](#slice-python-objects) |
| `obj.field = value;`, `obj[key] = value;` | Write to a Python attribute or item |
| `model(input)`, `loss.backward()` | Invoke a callable or a bound method |
| `x * scale + bias` | [Compute with a Python value](#arithmetic-with-python-values) and retain the result |
| `x[labels != -100]` | [Use a comparison result](#compare-python-values) as an index |
| `optimizer.step(closure: callback)` | Pass a Python callable with a keyword label |
| `call(*values, **options)` | [Forward a Python call](#forward-a-python-call) |
| `for batch in loader { ... }` | [Read one Python item at a time](#iterate-over-python-objects) |
| `for (inputs, labels) in loader { ... }` | [Unpack each Python batch](#unpack-python-iterables) |
| `PyObject::callback(score)` | Let Python call `score` positionally |
| `PyObject::named_callback(score)` | [Accept Python keywords](#call-a-goo-function-by-keyword) as well |

- The usual file and block scope rules apply. A local module tree or direct
  dependency named `python` keeps its meaning. Expose a Goo wrapper to
  share a Python operation with another package.
- A Python operation with an unknown result produces a `PyObject`.
  It holds the original Python reference. Give a value a class type to
  check it. An alias for `PyObject` alone performs no class validation.
- Convert results explicitly with `bool`, `int`, `i32`, `float`, `complex` or
  `str`. Use `int` for unbounded integers. The `i32` conversion wraps at
  32 bits. Printing a Python object uses Python's string representation.
- On a Python object, a dot call looks up a Python attribute. For example,
  `tensor.float()` calls the tensor method and `float(tensor)` asks for a
  Goo scalar. Put free functions in scope with explicit imports. For
  Python's length operation use `use python::builtins as py;` and
  `int(py::len(obj))`.
- Calls evaluate the callable first, then positional arguments, then
  keyword values in written order. Both hosts preserve the identity of
  Python objects and [shareable Goo dictionaries](#share-a-goo-dictionary-with-python).
  Both hosts copy stored mutable Goo lists, sets, bytearrays and
  memoryviews passed to Python. For example, NumPy's `shuffle` changes
  a [live Python list](#read-live-python-containers) in place. Passing
  a stored Goo list gives NumPy a copy, so the Goo list keeps its order.
  Both hosts [remove union tags](#handle-optional-and-union-values).
  Use `py::list([1, 2])` with
  `use python::builtins as py;` to share a mutable Python list.
  Wrap a Goo function with [`PyObject::callback`](#pass-a-goo-callback-to-python).
  Convert record fields explicitly to a tuple or a dictionary.
- A Python exception reaches the calling Python frame unchanged. Missing
  packages fail at load time. A misspelled attribute or incorrect argument
  list can fail at runtime. Give Goo callers [typed bindings](#declare-a-typed-python-function)
  for common operations.

Goo checks the entire package graph, including tests and local dependencies,
for the requested target. `goo check` checks Python compatibility without
executing Python. The default host can [run individual functions on other
backends](targets.md#choose-a-backend-for-one-function).
`goo check -t wasm` rejects Python imports and unannotated function
parameters, including those in unused declarations.
Keep reusable preprocessing in a separate portable package and depend on
it from the program that imports Python.

## Use an imported class

An imported class name has two uses. `Path("data/input.txt")` calls
Python. `path: Path` declares that the value must be an instance of
`pathlib.Path`, including subclasses. An alias like `use python::pathlib::Path as FilePath;`
works in either position. A qualified type like `pathlib::Path` has
the same meaning if you import the module.

```rust
use python::pathlib::Path;
use python::PyObject;

fn filename(path: Path) -> str { path.name$str }

fn main() {
  let p = Path("models/checkpoint.bin")$Path;
  let same: PyObject = p;
  assert(p is same);
  println(filename(p));
}
```

Goo checks a dynamic object when it enters a class-typed parameter,
binding or result. You can check it earlier with `$Path`. Python
callers of exported functions and callbacks get the same check.
A successful check retains the object. A mismatch raises `TypeError`.
An instance hook can run Python code and raise its own error.

Static types use the full import path. Goo rejects `filename("file")`
and also keeps distinct Python class paths separate. Use a postfix
check to request a more specific class on a Python reference. Passing
an instance back to `PyObject` keeps its identity. See
[RFC 0256](../rfcs/0256-python-class-types.md).

## Dispatch on Python objects

A `multi fn` group can distinguish live Python objects. Save this
example as `arrays.goo` and build it with
`goo build arrays.goo -t python -o arrays.pyc` in a NumPy environment.

```rust
use python::{PyObject, numpy as np};

multi fn array(x: np::ndarray) -> np::ndarray { x }
multi fn array(x: PyObject) -> np::ndarray { np::asarray(x)$np::ndarray }

pub fn add(a, b) {
  np::add(array(a), array(b))
}
```

```python
import numpy as np
import arrays

assert arrays.add([1, 2], np.array([3, 4])).tolist() == [4, 6]
```

Both parameters enter Goo as `PyObject`. Each call to `array` checks
whether the object is already an array. Only the fallback converts it.
An array subclass keeps its identity and its `__array_ufunc__` hook.
The same function handles two arrays, two lists or either mixed pair.

Goo uses Python's `isinstance` on the value. If two class overloads
match, `issubclass` can establish which is more specific. For example,
`torch.nn.Parameter` can win over `torch.Tensor` even through a parameter
typed as `Tensor`. A custom instance check can give different answers
for two objects of one class. Goo checks each call. A missing or
ambiguous runtime choice raises `TypeError`, which `.#try(TypeError)`
can catch. Errors from a class hook propagate normally.

An exact Python `int` matches Goo `int`. It supplies no evidence of
`i32` width. A raw list can match `List<int>` by its outer class, and
the handle checks individual elements on read. Faced with both
`List<int>` and `List<str>`, Goo cannot choose from the class alone.
Use `items$List<int>` to give the call an item contract. Dispatch
never reads or copies elements to guess. See
[RFC 0307](../rfcs/0307-multiple-dispatch.md).

## Call a model through an interface

Use a [structural interface](language.md#structural-interfaces) to
describe the operation an algorithm uses. A Python class can supply
that operation without importing Goo or inheriting from a shared base.
Save this program as `client.goo`.

```rust
use python::torch::Tensor;

interface Model {
  fn forward(self, value: Tensor) -> Tensor;
}

fn predict(model: Model, value: Tensor) -> Tensor {
  model.forward(value)
}

pub fn run(model, value: Tensor) -> Tensor {
  predict(model, value)
}
```

With PyTorch installed, run `goo build client.goo -t python --out-dir .`
or `goo build client.goo -t extension --out-dir .`. In the same directory
try the following client.

```python
import torch
import client

x = torch.tensor([[2., 3.]], requires_grad=True)
assert client.run(torch.nn.Identity(), x) is x
```

`Model` describes an operation. `Tensor` is the imported Python class.
The public wrapper accepts a dynamic model. The call checks each
returned tensor, keeping the actual object and its gradient history.
This example explicitly calls `forward`. Code relying on hooks around
`model(x)` should keep calling the module itself.

When a typed receiver has a known Python signature, Goo checks that
signature before running. For a dynamic receiver each call looks up
the method at that point, including changes made by earlier calls.
Missing methods, binding errors and exceptions propagate normally.
Use [`PyObject::attempt`](#recover-from-python-exceptions) to handle a
failure locally.

An imported [`Sequence<T>`](#read-a-live-python-sequence) still asks
Python to check the `collections.abc.Sequence` class. A Goo interface
checks only the declared operations. It can describe objects from
different classes.

## Define a Python subclass

Use `#[python(class)]` to create a Python class when the compiled
module is imported. The base can be any imported Python class that
supports normal subclass construction. For example, save this custom
PyTorch layer as `layers.goo`.

```rust
use python::torch::{Tensor, nn};

#[python(class)]
pub type Projection: nn::Module {
  #[protocol(init)]
  fn init(self, width: int) {
    super().__init__();
    self.proj = nn::Linear(width, width);
  }

  fn forward(self, x: Tensor) -> Tensor {
    self.proj(x).tanh()
  }
}

pub fn apply(layer: Projection, x: Tensor) -> Tensor {
  layer(x)
}
```

Run `goo build layers.goo --out-dir build` with a Python environment
containing PyTorch. Put `build` on `PYTHONPATH`. Use `-t extension` in a
second directory to build the same API as a native extension.

```python
import torch
from layers import Projection, apply

model = Projection(4)
assert isinstance(model, torch.nn.Module)
x = torch.randn(2, 4)
apply(model, x).square().mean().backward()
assert model.proj.weight.grad is not None
```

Put `self` first for an instance method. A method without `self`
is [static](#write-a-custom-backward-pass).
`#[protocol(init)]` names the initializer, which Python exposes as
`__init__`. Call the base initializer before registering PyTorch
children, parameters or buffers. A class without this method inherits
the Python constructor. Goo checks the constructor arguments when it
has a signature for them.

`super()` starts lookup after the declaring class in the instance’s
method resolution order. A Python subclass can inherit the Goo
initializer and call `super().forward(x)` from an override. Calling
`layer(x)` in Goo runs Python’s call protocol, including PyTorch’s
module hooks. Calling `layer.forward(x)` invokes the method directly.

Goo checks a declared class using its actual Python class object.
[Multiple dispatch](#dispatch-on-python-objects) can distinguish
it from the base even through a `PyObject` input. Goo infers fields
from direct assignments in the initializer. Reads see the current
Python attribute and check known types. Unknown values, `None`
placeholders and fields assigned more than once in the initializer
remain dynamic. If a replacement should work across module types, use
`self.proj = nn::Linear(width, width)$nn::Module;`.
`goo build layers.goo -t pyi --out-dir build` writes the class,
inferred fields and method signatures into `layers.pyi`.

Use a [named view](#give-a-python-object-a-named-view) to describe
an object that already exists. Use a [method export](#move-one-method-from-a-python-class)
if Python owns the class definition. To train a complete layer with
a child, parameter and buffer, see the [PyTorch example](../examples/torch_layers/README.md).
[RFC 0318](../rfcs/0318-python-classes.md) covers the restrictions on
bases and methods.

## Write a custom backward pass

A Goo subclass of `torch.autograd.Function` can supply both passes.
For a small example, save this as `torch_autograd.goo`. The derivative
of `x * x` is `2 * x`, so the backward pass multiplies the incoming
gradient by twice the saved input.

```rust
use python::torch::Tensor;
use python::torch::autograd::Function;
use python::torch::autograd::function::once_differentiable;

#[python(class)]
pub type Square: Function {
  fn forward(ctx, x: Tensor) -> Tensor {
    ctx.save_for_backward(x);
    x * x
  }

  #[once_differentiable]
  fn backward(ctx, grad: Tensor) -> Tensor {
    let x = ctx.saved_tensors[0]$Tensor;
    grad * x * 2.0
  }
}

pub fn square(x: Tensor) -> Tensor {
  Square.apply(x)
}
```

Build with `goo build torch_autograd.goo --out-dir build`. From
`build`, run the following in Python with PyTorch installed.

```python
import torch
from torch_autograd import square

x = torch.tensor(3.0, requires_grad=True)
y = square(x)
y.backward()
assert y.item() == 9.0
assert x.grad.item() == 6.0
print(x.grad.item())
```

Call `Square.apply(x)` to create an autograd node. PyTorch supplies
`ctx` and calls `forward`. Saving `x` with `ctx.save_for_backward(x)`
lets PyTorch manage its lifetime and detect changes to it. Calling
`y.backward()` supplies a unit gradient for this scalar and invokes
the Goo `backward` method. The imported `#[once_differentiable]`
decorator limits this example to first derivatives.

Inside a `#[python(class)]` body, a method with no `self` is a
Python static method. It receives exactly the arguments the caller
supplies. You can call a declared static method as `C.method(x)`,
`C::method(x)` or `instance.method(x)`. Goo checks the declared
signature and looks up the current Python callable on each call.
Generated `.pyi` stubs include `@staticmethod`.

A method decorator names an imported Python callable that preserves
the signature. Goo applies decorators from the one nearest the method
outwards, then sets up static binding. Decorator factories with
arguments and `classmethod` binding are outside this syntax.

For the same pattern with separate forward and gradient kernels, see
[FlashAttention](../examples/transformer_kernels/README.md#attention-in-a-training-step)
and [RFC 0320](../rfcs/0320-python-static-methods.md).

## Move one method from a Python class

Keep the class, constructor and base classes in Python. Put the body
of one method in Goo and mark its export with `#[python(method)]`.
For example, save this as `ops.goo`.

```rust
use python::torch::Tensor;
use python::torch::nn::Module;

#[python(method)]
#[python(defaults)]
pub fn forward(model: Module, x: Tensor, scale: float = 1.0) -> Tensor {
  (model.proj(x).tanh() * scale)$Tensor
}
```

Build with `goo build ops.goo -t extension --out-dir out` or use
`-t python` for bytecode. Put `out` on `PYTHONPATH` and run this with
the matching interpreter.

```python
import torch
import ops


class Block(torch.nn.Module):
  def __init__(self, width):
    super().__init__()
    self.proj = torch.nn.Linear(width, width)

  forward = ops.forward


block = Block(4)
x = torch.ones(2, 4)
loss = block(x, scale=0.5).sum()
loss.backward()
assert block.proj.weight.grad is not None
```

Python supplies `block` as the first argument of `block.forward(x)`.
Calling `block(x)` also runs the usual module hooks. A subclass can
override `forward` and use `super().forward(x)`. A direct call through
`ops.forward(block, x)` or `Block.forward(block, x)` needs the instance.
Assign on the class. A function stored directly on one instance
receives only the arguments you pass.

You can start with `pub fn forward(self, x) { self.proj(x).tanh() }`
under the same method attribute. Bare `self` has the same dynamic
behavior as any other unannotated input. In Goo the export is an
ordinary function that takes the receiver explicitly.

The native module exposes a [CPython instance method descriptor](https://docs.python.org/3/c-api/method.html#c.PyInstanceMethod_New).
Python cannot pickle that descriptor by itself. For a worker that
needs a standalone function, keep an ordinary `pub fn` export.
[RFC 0286](../rfcs/0286-python-instance-methods.md#guide) has a
standard-library example with inherited methods.

### Call the assigned method from Goo

Save the imports and `Block` definition above in `blocks.py`. Generate
the declaration with `goo build ops.goo -t pyi --out-dir stubs`. Put
`stubs`, `.` and the [directory containing PyTorch](#use-an-installed-library)
on the package's `type_paths`. A second Goo module can infer the
result of `forward`.

```rust
use python::blocks::Block;
use python::torch::Tensor;

pub fn project(block: Block, x: Tensor) -> Tensor {
  block.forward(x, scale: 0.5)
}
```

Goo checks the arguments after the receiver and checks the returned
tensor at runtime. Python still looks up `forward` on the instance.
As in Python, calling `forward` directly skips the outer module's call
hooks. Use `block(x)` to run those hooks.

A plain, annotated function defined in Python source can also supply a
method signature. In a stub the comment `#[python(method)]` immediately
above the function declares that it binds a receiver. Unmarked stubs,
decorated functions and uncertain assignments keep dynamic calls. See
[RFC 0289](../rfcs/0289-python-assigned-methods.md#guide) for the
standard-library example.

## Check a single result

`json::loads("42")$int` checks that Python returned an actual integer.
The check rejects `True`, subclasses of `int`, strings and objects with
an `__int__` method. Write `value.as::<int>()` to request conversion,
including Python's conversion hooks. `$i32` checks the signed 32-bit
range. `.as::<i32>()` wraps the converted integer to that width.

Use `obj.read()$[str][0].upper()` to check and copy the whole list.
With `use python::List;`, `obj.read()$List<str>[0].upper()` checks the
list class and the first item. The call runs once. The same
[container and scalar rules](#check-list-and-tuple-results) apply as
for typed bindings. `$PyObject` retains the reference. Catch a failed
check with `PyObject::attempt(() => obj.read()$[str])`.

## Forward a Python call

Use `*` to expand an iterable into positional arguments and `**`
to expand a mapping into keyword arguments. For example, you can
send a generator and an existing set of options to Python's `print`.

```rust
use python::builtins as py;

fn main() {
  let values = py::iter([3, 5]);
  let options = py::dict(sep: "/", end: "!\n");
  py::print(2, *values, 7, **options);
  let row = py::dict(**{"source": "train"}, count: 4);
  py::print(row["source"], row["count"]);
}
```

```text
2/3/5/7!
train 4
```

The [DataLoader example](../workloads/learn_records/src/main.goo)
sets `num_workers: 0` and `collate_fn: collate` in Goo and accepts
the project's batching options with `**options`.

- Put positional arguments and `*` sources before labels and `**`
  sources. Use several expansions if needed. Each source runs once
  and expands before the next argument runs. Use a finite iterable.
- A `*` source can be a Python object or a convertible Goo sequence,
  dictionary or set. A `**` source can be a Python mapping or a
  Goo dictionary with `str` keys. Python requires string keywords.
  Passing an iterable of pairs after `**` fails. A mapping can supply
  names that would be awkward to spell as Goo labels.
- Explicit labels must be unique. If a mapping supplies a duplicate
  keyword, Python raises `TypeError` before the callable runs.
  During `**` expansion, CPython also reports an `AttributeError`
  or a single-argument `KeyError` from a mapping as `TypeError`.
  Expanding a generator can consume it even if the call fails.
- These forms require a dynamic Python call. Use [`...pair`](language.md#tuple-arguments)
  to expand a tuple of known shape in Goo or Python calls. Passing
  `pair` without a prefix still supplies one argument.

See [RFC 0213](../rfcs/0213-python-call-expansion.md).

### What happens to a batch dictionary

Passing a Python dictionary to an unannotated parameter or to
`PyObject` keeps the original dictionary. A
[`Dict<str, T>`](#read-live-python-containers) checks individual reads
on that object. Use [`Mapping<str, T>`](#read-a-live-python-mapping)
for other mappings. Passing a plain dictionary to a Goo
[`dict<str, T>`](#check-string-dictionaries) checks all entries and
can require a copy.

`model(**batch)` passes the values as keyword arguments. The model can
change its own keyword collection without adding or removing keys in
`batch`. Each value is still the same Python object. A tensor keeps its
gradient history and changes to a nested list are visible to the caller.

For a single `**` source, Goo skips the positional argument list.
Bytecode uses CPython's keyword merge. A native extension can skip
the intermediate dictionary when both the dictionary and all its
keys are exact built-ins (`dict` and `str`) and the callable supports
[vectorcall](https://docs.python.org/3/c-api/call.html#c.PyObject_VectorcallDict).
It checks the keys on each call. Custom mappings still run Python
lookups. A callable that can receive the keyword dictionary itself
gets a private copy. Python may also build a dictionary for a function
that declares `**kwargs`.

The [epoch loop](../workloads/causal_epoch/src/batch.goo) makes a
separate shallow copy before removing `labels`. The original row
keeps the labels for the data loader and other consumers.

Run `bun scripts/benchmark_keywords.ts` after a release build to compare
Python, Goo bytecode and the native extension. The
[test](../tests/fixtures/keyword_batch.py) checks key order, identity
and isolation before timing 4, 64 and 512 fields. It measures a direct
return, a Python function, a callable instance and the extra work of
filtering labels. Each cell shows median nanoseconds per call across
nine rounds and peak bytes from a separate warmed `tracemalloc` call.
This measures Python allocations. It excludes Goo's native heap and
tensor storage. Use `GOO_PYTHON` to select the interpreter and
`GOO_BIN` to select the compiler. Set `GOO_BASELINE` to a second Goo
executable to compare both builds in the same process.

## Arithmetic with Python values

Use `Tensor` for tensor parameters and results. The
Python library handles device placement, numerical types and gradient
tracking. Request a scalar only when you need one.

```rust
use python::torch;
use python::torch::Tensor;

fn squared_error(predicted: Tensor, expected: Tensor) -> Tensor {
  ((predicted - expected) ** 2).mean()
}

fn main() {
  let x = torch::tensor([1.0, 3.0], requires_grad: true)$Tensor;
  let loss = squared_error(2.0 * x, torch::tensor([1.0, 4.0]));
  loss.backward();
  println(float(loss.item()), float(x.grad[1].item()));
}
```

With PyTorch this prints `2.5 4.0`. The [trainer](../workloads/byte_lm/src/model.goo)
uses the same operators for embeddings, normalization and a gradient
hook.

- Unary `-` and `~` accept a Python reference. For `+`, `-`, `*`, `/`, `%`,
  `**`, `<<`, `>>`, `&`, `|` and `^`, use a Python reference on at least
  one side. The other operand follows the [Python argument rules](#build-containers-at-a-python-call).
  For example, `x + [1, 2.5]` and `[1, 2.5] - x` let a NumPy array
  `x` apply its broadcasting rules. Goo supplies a list. NumPy
  chooses the result shape and dtype.
- Expressions follow [Goo precedence](language.md#operators) and
  evaluate from left to right. A Goo operand keeps its own type
  rules. A Goo [addition method](language.md#protocol-methods) on
  the left still takes priority. Python dispatch includes reflected
  operators and returns the original object. Use `tensor.matmul(x)`
  for a matrix product.
- `let mut x = tensor; x += delta;` rebinds `x` to `x + delta`.
  This uses ordinary addition. For an in-place tensor operation,
  call the appropriate Python method, such as `x.add_(delta)`.
  A [Python attribute or item](#assign-python-attributes-and-items)
  still requires plain `=`.

See [RFC 0207](../rfcs/0207-python-arithmetic.md).

## Compare Python values

A rich comparison involving a `PyObject` returns a `PyObject`. For
example, a PyTorch tensor comparison gives a mask that can select
the non-padding labels. Both the mask and the indexed tensor stay
on their original device.

```rust
use python::{PyObject, torch};

fn score_rows(scores: PyObject, labels: PyObject) -> PyObject {
  scores[labels != -100]
}

fn main() {
  let labels = torch::tensor([3, -100, 1]);
  let scores = torch::tensor([2.0, 4.0, 5.0], requires_grad: true);
  score_rows(scores, labels).sum().backward();
  println(float(scores.grad[0]), float(scores.grad[1]), float(scores.grad[2]));
}
```

With PyTorch this prints `1.0 0.0 1.0`. See the
[completion scorer](../workloads/byte_lm/src/record_score.goo) and
[array and tensor checks](../tests/fixtures/python_masks.py).

- Use `==`, `!=`, `<`, `<=`, `>` or `>=` with a Python object on at
  least one side. A comparison such as `x == [1, 2]` uses the same
  arguments as Python arithmetic. Python handles subclass priority, reversed comparisons
  and errors. Each operand runs once.
- Convert the result explicitly for a condition. For a scalar,
  `if bool(count > 0) { ... }` asks Python for a truth value.
  With a tensor, choose a reduction such as
  `bool((labels != -100).any().item())`. An unreduced mask with
  multiple elements may reject a truth test.
- For [identity](#check-python-identity) use `value is other`.
  Even `value == value` can run custom Python code.
- Two static Goo operands keep their usual rules. Structural
  equality needs boolean equality for every component. To compare
  several tensors, choose how to reduce their masks explicitly.

See [RFC 0217](../rfcs/0217-python-comparisons.md).

## Check Python identity

Use `value is other` to check whether two Python references
designate the same object. The result is a Goo `bool`, even
for tensors. The test skips equality and truth conversion.

```rust
use python::{PyObject, builtins as py};

fn inspect(value: PyObject, other: PyObject) {
  println(value is other, value is not None, py::type(value) is py::list);
}

fn count(value: i32 | None) -> i32 {
  if value is not None { value + 1 } else { 0 }
}

fn main() {
  let first = py::list([1, 2]);
  let copy = py::list(first);
  inspect(first, first);
  inspect(first, copy);
  println(count(7), count(None));
}
```

Both lists contain the same numbers. Only the first call passes
the same list twice. This prints

```text
true true true
false true true
8 0
```

- Put a `PyObject` on the left. The right side accepts a
  reference name, an imported name like `torch::float64`, a
  Boolean or `None`. Use `is not` to invert the test.
  `value is true` excludes the Python integer `1`.
- On a raw `PyObject` or an unannotated parameter, the prelude calls
  `value.is_none()` and `value.is_some()` test `value is None` and
  `value is not None`. Both return a Goo `bool` without looking up a
  Python attribute. A receiver with a declared Python class keeps its
  own methods. To call a same-named method on a dynamic object, read
  the attribute first, as in `let check = value.is_none; check()`.
- Parenthesize a [computed right reference](../rfcs/0242-python-identity-expressions.md).
  Use `tokens.weight is (head.weight)` to check weight sharing
  or `value is not (table[key])` to test a stored Python object.
  Each side runs once, left first. In `ready && first() is (second())`
  neither call runs when `ready` is false.
- An ungrouped dot, call or index still applies to the test
  result. For example, `value is target.item` tries to read
  `item` from a Boolean. Write `value is (target.item)`.
  Existing type syntax wins where both readings are possible.
  Use a block like `value is ({ a | b })` for a bitwise expression.
  Computed values must be `PyObject`, `bool` or `NoneType`.
- To check for the exact Python class use `py::type(value) is py::list`.
  For a list or subclass use `bool(py::isinstance(value, py::list))`.
  To check a tensor's missing gradient use `parameter.grad is None`.
  Two tensors sharing storage can still be different objects.
- When the left operand has a [Goo union type](language.md#unions-and-overloads),
  both operators test its member tag. In the example, `count`
  sees an `i32` in the successful branch. In `PyObject?`, Python's
  `None` selects the missing arm even when the input originated in a
  `PyObject` variable. This test uses identity and never calls
  `__eq__` or `__bool__`.
  The [guard rules](../rfcs/0232-short-circuit-narrowing.md)
  explain when a type is narrowed.

See the [tensor checks](../packages/tensors/src/torch.goo) and
[RFC 0231](../rfcs/0231-python-identity.md).

## Test membership in a Python object

Use `key in source` or `key not in source` directly in a condition.
Both give a Goo `bool`. A dictionary tests its keys, so a field
containing `None` still counts as present.

```rust
use python::{PyObject, builtins as py};

fn has_mask(batch: PyObject) -> bool {
  "attention_mask" in batch && "error" not in batch
}

fn main() {
  let batch = py::dict(attention_mask: [1, 1, 0]);
  let stream = py::iter([4, 5, 6]);
  println(has_mask(batch), 5 in stream, int(py::next(stream)));
  println(4 not in [1, 2], 7 not in 1..7);
}
```

This prints `true true 6` and `true true`. The iterator advances
through 5, leaving 6 for the call to `next`. A failed search can
exhaust the iterator. See the [trainer's mask check](../workloads/causal_epoch/src/batch.goo)
and [optimizer validation](../workloads/causal_epoch/src/optimizer.goo).

- For a Python source, supply any supported Python argument as
  the key. For example, `(1, 2) in table` looks up a tuple in a
  Python dictionary. A list key raises `TypeError`. Python decides
  whether the key is valid for that object.
- Python checks the type's `__contains__` and tests its return value
  for truth. It can fall back to iteration or integer indexing.
  Exceptions propagate, including errors from comparisons during a
  search. In particular, some tensor comparisons produce a mask
  without a single truth value.
- The operator evaluates the key first. The built-in function
  `contains(source, key)` evaluates the source first. A local
  function named `contains` still has its usual lexical scope.
  Calling `source.contains(key)` on a Python object invokes its
  own attribute.

See [RFC 0230](../rfcs/0230-python-membership.md).

## Read Python items by key

A [named view](#give-a-python-object-a-named-view) can describe the
elements of a specific PyTorch `ModuleList`. With [PyTorch sources](#use-an-installed-library)
on the type path, this program prints `64` for the 8 × 8 output
projection in the first attention layer.

```rust
use python::torch::nn::{ModuleList, TransformerEncoder, TransformerEncoderLayer};

#[pyi]
type Encoder: TransformerEncoder {
  layers: Blocks;
}

#[pyi]
type Blocks: ModuleList {
  #[protocol(getitem)]
  fn at(self, _: int) -> TransformerEncoderLayer;
}

fn main() {
  let layer = TransformerEncoderLayer(8, 2, batch_first: true);
  let model = TransformerEncoder(layer, 2)$Encoder;
  let weight = model.layers[0].self_attn.out_proj.weight;
  println(int(weight.numel()));
}
```

`model.layers[0]` has type `TransformerEncoderLayer`. Goo follows
the [constructor assignments](#infer-layers-from-python-constructors)
to infer `Tensor` for `weight`. Python still selects the item.
If you replace a layer, the next read sees its replacement. A saved
value keeps the original object.

- Give `#[protocol(getitem)]` exactly one required key after `self`.
  Use the role on a view or in a file-local `#[pyi] impl`. The name
  `at` labels the signature. Python receives the usual `layers[i]`
  operation, and negative keys and exceptions keep Python behavior.
- Without a declaration, Goo can use annotations on `__getitem__`,
  including [overloads](#use-overloaded-functions). Unknown results
  stay dynamic. A result annotated `list[int]` keeps the original row
  live, so `rows[i][j] = x` updates it.
- A tuple in `table[(row, name)]` is one key. Slices, comma-separated
  axes and writes use their usual Python rules. An item signature
  does not constrain the setter or the element type of a `for` loop.

The [standard-library example](../rfcs/0269-python-item-reads.md#guide)
uses a `UserList` and shows the result of a replacement.

## Share a dataset algorithm with Goo

The [standard sequence interface](standard_library.md#reading-a-sequence)
lets one algorithm read a Goo list or an existing Python dataset.
Use it when the algorithm needs a length and indexed reads. The
dataset can keep its own base class.

```rust
use std::collections::Sequence;
use python::torch::Tensor;

fn ends<T>(rows: Sequence<T>) -> (T, T) {
  (rows[0], rows[rows.len() - 1])
}

pub fn read(dataset) -> (Tensor, Tensor) {
  ends::<Tensor>(dataset)
}

pub fn numbers() -> (i32, i32) {
  ends([4, 7, 9])
}
```

Build this as `client` and run the following with CPU PyTorch.
The dataset must be nonempty. Only the two requested items need to
be tensors.

```python
import torch
from torch.utils.data import Dataset
import client

class Samples(Dataset):
  def __init__(self, items):
    self.items = items
    self.reads = []

  def __len__(self):
    return len(self.items)

  def __getitem__(self, i):
    self.reads.append(i)
    return self.items[i]

x = torch.tensor(3., requires_grad=True)
y = torch.tensor(5., requires_grad=True)
data = Samples([x, object(), y])
a, b = client.read(data)
assert data.reads == [0, 2]
assert a is x and b is y
(a * b).backward()
assert x.grad.item() == 5 and y.grad.item() == 3
assert client.numbers() == (4, 9)
```

Goo uses Python's `len(dataset)` and `dataset[i]` operations.
Converting the receiver to the interface runs neither operation.
A known `__getitem__` signature can supply the item type, including
an overload selected by the index type. The dynamic entry point
above specifies `Tensor` explicitly. A bad item raises `TypeError`
when read. Python exceptions keep their original identity.

Use [a live Python sequence](#read-a-live-python-sequence) when the
Python API itself requires `collections.abc.Sequence`. Both names
can appear in a file with `use python::collections::abc::Sequence as PythonSequence;`.

## Read live Python containers

Use `List<T>`, `Dict<K, V>` and `Set<T>` when the container belongs
to Python. Import them from `python`. The spellings `PyList`, `PyDict`
and `PySet` are equivalent and can avoid a local name conflict.

```rust
use python::{Dict, List};

pub fn next_token(batch: Dict<str, List<int>>) -> int {
  let ids = batch["ids"];
  ids[0] + 1
}
```

Calling `next_token({"ids": [7, "pending"]})` from Python returns `8`.
Goo checks the dictionary class on entry, the list class on lookup,
and the integer at index zero. It leaves the second item alone.
Reading that item with `ids[1]` would raise `TypeError`. Use
`ids[1].#try(TypeError)` to handle the failed check.

| Type in Goo | What Goo checks | Identity |
| --- | --- | --- |
| `List<int>` | Python `list` on entry and one `int` per read | Original list |
| `Dict<str, int>` | Python `dict` on entry and the keys or values read | Original dictionary |
| `Set<str>` | Python `set` on entry and each visited `str` | Original set |
| `[int]` or `list<int>` | Every item in a checked Python result | Goo snapshot |
| `dict<str, int>` | All entries of a plain Python result | [Checked Goo dictionary](#share-a-goo-dictionary-with-python) |

Python subclasses work. Indexing and iteration call the object's
Python methods. Repeated reads see changes through other aliases.
The type arguments describe checked reads. Python still controls
writes to its own containers. Use `PyObject` for a dynamic element
such as `Dict<str, PyObject>`.

Bind a [shared Goo dictionary](#share-a-goo-dictionary-with-python)
to `Dict<K, V>` first. You can then use that handle as
`Mapping<K, V>` or `Iterable<K>`.
All three handles point to the same object. A [dispatching call](#dispatch-on-python-objects)
can still recognize the original `dict<K, V>` through any of them.

For `matrix: List<List<int>>`, `matrix[0][1]` checks the first row
and then the requested integer. A `List<(str, float)>` checks the
tuple length and both fields each time a row is read. Use
`value$[(str, float)]` for an eager copy of every row.

Python annotations such as `list[int]`, `dict[str, list[int]]` and
`set[str]` give these live types. Generated stubs use Python's own
spellings. For more general inputs, use [`Sequence`](#read-a-live-python-sequence)
or [`Mapping`](#read-a-live-python-mapping). The [RFC 0306 guide](../rfcs/0306-live-python-containers.md#guide)
shows a Python repair and a second Goo read through the same handle.

## Read a live Python sequence

A PyTorch `Subset` stores the indices of the examples to visit. With
[PyTorch on the type path](#use-an-installed-library), Goo can read
the `Sequence[int]` annotation on `indices`. These two lookups return
integers. The dataset itself is never indexed.

```rust
use python::torch::utils::data::Subset;

pub fn limits(part: Subset) -> (int, int) {
  let ids = part.indices;
  (ids[0], ids[-1])
}
```

Build the package as a Python module named `subset`. Put its output
directory on `PYTHONPATH` and run this Python client.

```python
from torch.utils.data import Subset
from subset import limits

ids = [8, 2, 5]
part = Subset(range(10), ids)
assert limits(part) == (8, 5)
ids[-1] = 7
assert limits(part) == (8, 7)
assert part.indices is ids
```

Use `use python::collections::abc::Sequence;` to declare the same
contract on a Goo parameter, for example `rows: Sequence<Tensor>`.
Goo checks the [Python sequence class](https://docs.python.org/3.14/library/collections.abc.html#collections.abc.Sequence)
without requesting the length or inspecting any row. Only an integer
lookup or iteration checks an item. A bad value can stay unnoticed
until that item is read. A negative index goes directly to Python.

| Input | What Goo checks | When items are checked |
| --- | --- | --- |
| `Sequence<T>` | A Python sequence | Each integer lookup and each item consumed by a loop |
| [`Iterable<T>`](#accept-a-python-iterable) | A Python iterable, including a generator | Each item consumed by a loop |
| [`[T]`](#check-list-and-tuple-inputs) | A built-in Python list | All items on entry |

A sequence can supply an iterable of the same item type. An iterable
can be a one-shot cursor, so use `rows$Sequence<int>` to check for
indexing support when needed. Slices and dynamic Python keys keep
their Python results. A file-local `#[pyi]` item signature takes
priority. See [RFC 0290](../rfcs/0290-python-sequence-reads.md#guide)
for a standard-library example with a lazy sequence.

## Read a live Python mapping

If a project already annotates a batch as `Mapping[str, Tensor]`,
Goo can use that annotation from Python source or a stub. You can also
write `Mapping<str, Tensor>` on a Goo parameter. In this example Python
chooses which input name to use. The loader can supply a dictionary
or a custom mapping that loads each tensor on demand.

```rust
use python::collections::abc::Mapping;
use python::torch::Tensor;

pub fn loss(model, batch: Mapping<str, Tensor>, name: str) -> Tensor {
  let prediction = model(batch[name])$Tensor;
  let target = batch.get("target");
  if target is None { return prediction.sum()$Tensor; }
  let error = prediction - target;
  error.square().mean()$Tensor
}
```

The [PyTorch test](../tests/cli/python_mappings.rs) supplies a batch
whose length and iteration operations raise. The model sees the same
tensor as the caller, and the gradients match Python. A wrong type in
an unused field causes no error. Selecting that field raises `TypeError`
before the model runs.

| What the caller knows | Goo parameter | When Goo checks the contents |
| --- | --- | --- |
| Python chooses the fields and types | `batch` or `batch: PyObject` | Explicit checks in your code |
| Computed names select values of one type | `batch: Mapping<str, Tensor>` | On each lookup or iteration |
| Each field has its own type | [`batch: Batch` from a TypedDict](#read-a-python-typeddict) | On reads of known fields |
| The whole dictionary should be validated | [`batch: dict<str, Tensor>`](#check-string-dictionaries) | On entry, including unused fields |

Both `python::typing::Mapping` and `python::collections::abc::Mapping`
use the runtime class `collections.abc.Mapping`. Neither requires a
copy. A later read sees any changes made through other references.
`batch[name]` keeps Python's lookup errors. `batch.get(name)` includes
`None` in the result, while `batch.get(name, default)` includes the
default's type. A dynamic or mutable default can leave the result
dynamic. Goo still checks a known key type.

When a Python annotation uses `Mapping[str, Any]`, Goo keeps the
string key type and lets Python supply each value. For example, a
PyTorch `load_state_dict` method with that signature can receive the
original state dictionary, including its metadata.

Iterating a mapping or `.keys()` yields keys. `.values()` yields values
and `.items()` yields pairs. Goo checks each item as the loop requests it.
Other methods use ordinary Python dispatch. For a runnable example
using only Python's standard library, see
[RFC 0285](../rfcs/0285-python-mapping-reads.md#guide).

## Declare Python keys in Goo

When Goo creates a Python dictionary, use a [named view](#give-a-python-object-a-named-view)
to share the types of its keys across packages. A quoted name describes
a key. An unquoted name describes an attribute. For example, `"items"`
and `items` can describe different values on the same object.

```rust
use python::builtins as py;

#[pyi]
pub type Report: py::dict {
  "tokens": int;
  "loss": float;
  "run-id": str;
}

fn main() {
  let report = py::dict(tokens: 8n, loss: 0.25)$Report;
  let tokens = report["tokens"];
  let loss = report["loss"];
  let label = report.get("run-id", "local");
  println(label.upper(), tokens + 1n, loss);
}
```

This prints `LOCAL 9 0.25`. The `$Report` check accepts a Python
dictionary or subclass. It keeps the original object and reads no keys.
Each subscript runs once. A missing key raises Python's `KeyError`.
A value of the wrong type raises `TypeError` when read.

- A literal key selects its declaration before the general
  [item signature](#read-python-items-by-key) on the same view.
  Goo then tries file-local `#[pyi] impl` signatures, then Python
  annotations. A computed key skips the literal declarations.
  Use `PyObject` for mutable values that lack their own view.
- On `py::dict` the key also types [`get` and its default](#supply-a-default-with-get).
  Here `report.get("loss")` gives `float | None`. A declared method
  takes priority. A key on another class describes only a subscript.
- At a Python boundary choose either the live view or a
  [dictionary snapshot](#check-string-dictionaries). A runtime
  class check cannot distinguish them in a union.

See [RFC 0281](../rfcs/0281-python-literal-key-signatures.md#guide)
for a function returning the view. The [epoch package](../workloads/causal_epoch/README.md#read-epoch-reports-in-goo)
uses the same approach for PyTorch training and validation reports.
If a Python library already describes its keys, use its `TypedDict` directly.

## Read a Python TypedDict

A Python `TypedDict` can give each field its own type. In the
[local example](../rfcs/0271-python-typed-dicts.md#guide),
`batch["source"]` is a `str` and `batch["tokens"]` is an `int`.
The optional `"label"` key can be absent. Use `"label" in batch`
to guard the read. A missing key still raises Python's `KeyError`.

With [installed PyTorch annotations](#use-an-installed-library)
that include `FlexKernelOptions`, this program reads an integer
and a Boolean from the options for an attention kernel.

```rust
use python::torch::nn::attention::flex_attention::FlexKernelOptions;

pub fn describe(options: FlexKernelOptions) -> (int, bool) {
  let width = options.get("BLOCK_M", 64);
  let scaled = options.get("PRESCALE_QK", false);
  (width, scaled)
}

fn main() {
  let options = FlexKernelOptions(PRESCALE_QK: true);
  let (width, scaled) = describe(options);
  println(width, scaled);
}
```

This prints `64 true`. A Python caller can pass a regular dictionary
directly to `describe`.
The check at entry accepts a `dict` or subclass. Goo checks each
selected field after Python looks it up. No other keys are read.
If another reference replaces a value, the next read sees the change.

- Goo reads class and functional `TypedDict` declarations, including
  imported aliases, inherited fields and string annotations. A field
  can itself name another `TypedDict`. If `Batch` appears only in a
  stub, import the module with `use python::batches;` and use
  `batches::Batch` as the type. A direct import of `Batch` would
  require the name at runtime.
- `NotRequired[T]` and `total=False` allow an absent key. Reading
  a present value gives `T`. `T | None` allows `None`
  as a value. Use [a guard on the value](#handle-optional-and-union-values)
  when that matters.
- A computed key, an unknown key or a field with an unsupported
  annotation gives `PyObject`. A known `list[int]` field gives a
  live `PyList<int>`. A local
  `#[protocol(getitem)]` on the Python `dict` class takes priority.
- Typed dictionaries share the same runtime class. Goo can check
  `Batch | None` at a Python boundary. To distinguish two different
  dictionaries, use your own condition and an explicit `$Batch`
  check.

### Supply a default with get

In the attention example, `BLOCK_M` defaults to `64`. The field
and default are integers, so `width` has type `int`. A different
default can give a union. For example, `batch.get("count", "unknown")`
gives `int | str` when `count` has type `int`.

With a [mixed batch](../workloads/byte_predictor/README.md#read-mixed-batches-with-typeddict),
`let labels = batch.get("labels");` gives `Tensor | None`. This
handles a missing key and a stored `None` identically. Even required
fields can be missing from a live Python dictionary. To distinguish
these cases, test membership and use `batch["labels"]`.

Python looks up `get`, evaluates the default even on a hit and calls
the method once. Goo checks only the result. A computed key, an
unknown default type, expanded arguments or an ambiguous union
keeps the call dynamic. See the [runnable example](../rfcs/0272-python-typed-dict-get.md#guide).

## Assign Python attributes and items

Use the same selectors as for reading a Python object. Here both
bindings refer to the same optimizer. A write through either binding
is visible through the other.

```rust
use python::builtins as py;
use python::types::SimpleNamespace;

fn main() {
  let group = py::dict(lr: 0.003);
  let optimizer = SimpleNamespace(param_groups: py::list([group]));
  let alias = optimizer;
  optimizer.active = true;
  optimizer.param_groups[0]["lr"] = 0.001;
  alias.type = "adamw";
  println(bool(alias.active), str(optimizer.type), float(group["lr"]));
}
```

This prints `true adamw 0.001`. The [trainer](../workloads/byte_lm/src/fine_tune.goo)
uses the same syntax to update an AdamW optimizer's learning rate.
The [model](../workloads/byte_lm/src/model.goo) assigns registered
layers to a PyTorch `ModuleDict`.

- Writes work through a `PyObject` parameter, capture or expression.
  `let` keeps a reference fixed. Use `let mut` when you also need
  to rebind that local. [Goo collection updates](language.md#indexed-updates)
  still replace a mutable local with an updated value.
- Goo evaluates the receiver, key and right side in that order, once
  each. Python evaluates the right side first. When porting a write
  whose right side affects the receiver or key, compute the value in
  a separate `let` first to preserve Python's order.
- A plain write calls the setter without reading the final attribute
  or item. Intermediate lookups use Python normally. Keys and values
  follow the rules for Python call arguments. An early return skips
  the write. Exceptions retain their original type and identity.
- Use plain `=`. To set a dynamic name call `py::setattr(obj, name, value)`.
  Import `use python::builtins as py;` for this helper. Write a
  slice directly with `row[1..3] = [3, 5, 7];`.

See [RFC 0204](../rfcs/0204-python-object-assignment.md) and the
[shared Python client](../tests/fixtures/python_writes.py).

## Slice Python objects

Use `..` for a Python slice with an exclusive stop. A comma passes a
single tuple to the receiver. For example, the [training loop](../workloads/byte_lm/src/corpus.goo)
can split each row of token IDs into two overlapping views.

```rust
use python::{PyObject, torch};

fn split_labels(row: PyObject) -> (PyObject, PyObject) {
  (row[.., ..-1], row[.., 1..])
}

fn main() {
  let data = torch::arange(8).reshape(2, 4);
  let (inputs, labels) = split_labels(data);
  inputs[.., 1] = 99;
  println(str(labels.tolist()));
}
```

PyTorch shares storage for these views. The write reaches the first
column of `labels`, so this prints `[[99, 2, 3], [99, 6, 7]]`.

| Goo | Key passed to Python |
| --- | --- |
| `x[..]` | `slice(None, None)` |
| `x[1..-1]` | `slice(1, -1)` |
| `x[.., -1, ..]` | `(slice(None), -1, slice(None))` |
| `x[i,]` | `(i,)` |
| `x[i, j]` or `x[(i, j)]` | `(i, j)` |
| `x[(1..4)]` | `range(1, 4)` |

The object decides how to handle negative positions and out-of-range
bounds, and whether a slice creates a copy or a view. A Python list
slice is a copy. Each expression runs once in order, starting with
the receiver, then the keys and their bounds. For a write, the
assigned value comes last. Use `x[i][j]` for two lookups.

A Python receiver requires a half-open slice. To specify a step, use
`x[py::slice(None, None, -1)]` with `use python::builtins as py;`.
See [RFC 0209](../rfcs/0209-python-slices.md) and the
[view and gradient checks](../tests/fixtures/python_slice_views.py).

## Iterate over Python objects

Use `for` with a Python iterable, including generators, files and
PyTorch data loaders. A loop asks Python for an iterator once and then
requests one item for each pass through the body.

```rust
use python::{PyObject, builtins as py};

fn visit(rows: PyObject) {
  for row in rows {
    if int(row) == 2 { break; }
    println(row);
  }
}

fn main() {
  let rows = py::iter([1, 2, 3, 4]);
  visit(rows);
  println([int(row) for row in rows]);
}
```

This prints `1` and `[3, 4]`. A loop over a list starts again at
the beginning. A loop over the same iterator picks up where the
previous one stopped. A `break` or early return leaves the next
item available. Use [`with`](#use-a-python-context-manager) to close
a resource when leaving its scope.

- A dynamic source yields `PyObject`. A [typed Python iterator](#keep-python-iterator-items-typed)
  or [iterable](#accept-a-python-iterable) supplies its item type.
  Python `None` is an ordinary item.
  Iteration keeps identity, including a tensor's gradient history.
  Convert individual values explicitly. For a Python pair use a
  [tuple binding](#unpack-python-iterables).
- A noniterable fails at runtime. Errors from the producer or the
  body reach the caller. Only exhaustion during the request for the
  next item ends the loop normally.
- A comprehension collects its results. For an unbounded generator,
  use a loop with an explicit stopping condition. Keep the ordinary
  rules for [Goo iteration methods](language.md#lazy-iteration) when
  returning a Python object from `iter(self)`. See [RFC 0205](../rfcs/0205-python-iteration.md).

### Keep Python iterator items typed

A Python generator can already describe its items. With [PyTorch
sources](#use-an-installed-library) on the type path, the return
annotation of `model.named_parameters()` gives each iteration a
`(str, Parameter)` pair. Goo checks each pair when it arrives.
The parameter stays attached to the model.

For a particular `ModuleList`, use an [explicit view](#give-a-python-object-a-named-view)
to describe the iterator that Python returns. This loop runs the
blocks of a PyTorch encoder without masks or a final normalization
layer. Calling each block through Python keeps its forward hooks.

```rust
use python::collections::abc::Iterator;
use python::torch::nn::{ModuleList, TransformerEncoder, TransformerEncoderLayer};
use python::torch::Tensor;

#[pyi]
type Encoder: TransformerEncoder {
  layers: Blocks;
}

#[pyi]
type Blocks: ModuleList {
  #[protocol(iter)]
  fn blocks(self) -> Iterator<TransformerEncoderLayer>;
}

#[pyi]
impl TransformerEncoderLayer {
  #[protocol(call)]
  fn run(self, _: Tensor) -> Tensor;
}

pub fn encode(model: Encoder, x: Tensor) -> Tensor {
  let mut state = x;
  for block in model.layers {
    state = block(state);
  }
  state
}
```

Save this as `blocks.goo` and run `goo build blocks.goo -t python -o blocks.pyc`.
Try it in the same directory with a matching Python interpreter and
PyTorch installed.

```python
import torch
from torch import nn
import blocks

layer = nn.TransformerEncoderLayer(8, 2, dropout=0.0, batch_first=True)
model = nn.TransformerEncoder(layer, 3, enable_nested_tensor=False)
x = torch.randn(2, 4, 8)
output = blocks.encode(model, x)
assert torch.equal(output, model(x))
output.square().sum().backward()
assert model.layers[0].linear1.weight.grad is not None
```

- `Iterator<T>` describes one live Python iterator. Import `Iterator`
  from `python::collections::abc` or `python::typing`. A check such as
  `cursor$Iterator<int>` tests the class without advancing the stream.
  A `for` loop checks each item before the pattern and guards.
  Breaking leaves the remaining items available to the next consumer.
- Use `#[protocol(iter)]` with only `self` and an iterator result.
  A view takes priority over a file-local `#[pyi] impl`, then an
  annotated `__iter__`. A mapping can yield keys while its
  [subscript](#read-python-items-by-key) returns values.
- Use a scalar, a class, a view, a [TypedDict](#read-a-python-typeddict),
  a fixed tuple or a supported union for the item type. Choose
  [`List`, `Dict` or `Set`](#read-live-python-containers) for live
  containers, or `PyObject` for an untyped value. Unknown item types and asynchronous producers do
  not provide a typed loop. Python consumers that advance the
  iterator themselves control those reads.

The [standard-library example](../rfcs/0270-python-iterator-items.md#guide)
shows how to break and resume. The [encoder test](../tests/fixtures/torch_iterators.py)
checks named parameters, gradients, hooks and live block replacement.

### Accept a Python iterable

When a function only needs to loop, give it `Iterable<T>`. The
[mixed batch client](../workloads/byte_predictor/README.md#read-mixed-batches-with-typeddict)
uses `Iterable<MixedBatch>` for a DataLoader, a generator and a
list of cached batches. Here is the same pattern for numbers.

```rust
use python::collections::abc::Iterable;

pub fn first(rows: Iterable<int>) -> int | None {
  for n in rows { return n; }
  None
}
```

Build this as `client`. A list gives each loop a fresh iterator.
A generator resumes at the next value, even across calls.

```python
import client

rows = [3, 5]
assert client.first(rows) == client.first(rows) == 3
stream = (n for n in rows)
assert client.first(stream) == 3
assert client.first(stream) == 5
assert client.first(stream) is None
```

Import `Iterable` from `python::collections::abc` or `python::typing`.
Goo also reads `Iterable[T]` in Python sources and stubs. A boundary
check tests `collections.abc.Iterable`. Only the loop requests each
item and checks its type. A class that relies solely on the old
`__getitem__` sequence fallback can use a dynamic `PyObject` loop.

A Goo `Iterator<T>` can pass directly to `Iterable<T>`. To obtain
a cursor explicitly, call Python's `iter`. For a Python function
annotated with `Iterable[T]`, a compatible Goo collection can also
pass through its ordinary conversion. A dictionary supplies its
keys. [RFC 0273](../rfcs/0273-python-iterable-items.md) describes
the distinction between these calls.

### Read one item with iter and next

Use Python's `iter` once when you want the first item and the rest
of the stream. The returned cursor can cross back into Python or
continue through a Goo loop.

```rust
use python::builtins as py;
use python::collections::abc::{Iterable, Iterator};

pub fn split_first(rows: Iterable<int>) -> (int | None, Iterator<int>) {
  let cursor = py::iter(rows);
  (py::next(cursor, None), cursor)
}
```

```python
import client

stream = iter([3, 5, 7])
head, rest = client.split_first(stream)
assert head == 3 and rest is stream
assert list(rest) == [5, 7]
head, rest = client.split_first([])
assert head is None and list(rest) == []
```

For an `Iterator<T>`, `py::next(cursor)` checks the result as `T`
and raises `StopIteration` on exhaustion. With a default, the
result can also have the default's type. Python evaluates that
argument on every call. A yielded `None` and a `None` default
look identical. Use a fresh `py::object()` as a sentinel and test
with `is` if the difference matters.

Goo recognizes direct imports of these two functions, including
aliases. A saved function value, unknown item type or expanded
argument list keeps dynamic behavior. The
[predictor test](../tests/fixtures/predictor_mixed.py) checks that
reading the first [mixed batch](../workloads/byte_predictor/README.md#read-mixed-batches-with-typeddict)
preserves the tensors and leaves the same remaining batches.

### Pair named parameters with gradients

Use Python's `zip` when your project already supplies several
iterators. In the [encoder example](#keep-python-iterator-items-typed),
`named_parameters()` yields `(str, Parameter)`. Pair it with the
gradient stream and number the results. Add this function to the
same file with the [PyTorch sources](#use-an-installed-library)
on the type path.

```rust
use python::builtins as py;
use python::collections::abc::Iterable;
use python::torch::nn::parameter::Parameter;

pub fn named_gradients(
  model: Encoder, gradients: Iterable<Tensor>
) -> [(int, str, Parameter, Tensor)] {
  let rows = py::zip(model.named_parameters(), gradients, strict: true);
  [(i, name, p, g) for (i, ((name, p), g)) in py::enumerate(rows)]
}
```

After rebuilding `blocks`, use the same `model` and `x` in Python.

```python
weights = tuple(model.parameters())
loss = blocks.encode(model, x).square().sum()
grads = torch.autograd.grad(loss, weights)
rows = blocks.named_gradients(model, grads)
for i, name, p, g in rows:
  assert p is weights[i] is model.get_parameter(name)
  assert g is grads[i]
```

`py::enumerate` preserves the item and adds an `int` index. Use
`start: 1` for one-based numbering. A `py::zip` row has one field
per input. Unknown columns stay `PyObject` alongside typed ones.
The calls are lazy. The comprehension above collects the rows.
Python stops at the shorter input by default. With `strict: true`
it raises `ValueError` when it discovers unequal lengths. See
[RFC 0275](../rfcs/0275-python-enumerate-zip.md) for call forms
and [the gradient comparison](../tests/fixtures/torch_iterators.py)
for checks after layer replacement.

## Unpack Python iterables

Name each field when you know how many items to expect. This also
works for generators without a length or integer indexing.

```rust
use python::builtins as py;

fn main() {
  let data = py::dict(red: 2, blue: 5);
  let mut total = 0n;
  for (name, count) in data.items() {
    println(str(name), int(count));
    total += int(count);
  }
  let (left, right) = py::iter([4, 6]);
  println(total, int(left) + int(right));
}
```

This prints `red 2`, `blue 5` and `7 10`. Each field from this
dynamic iterator is a live `PyObject`. In the [training loop](../workloads/learn_records/src/main.goo),
`for (inputs, labels) in loader` keeps both tensors intact.

- Use a tuple pattern in an ordinary binding, loop, comprehension,
  function parameter or lambda. Write `(item,)` for one field.
  In `row @ (x, y)`, `row` keeps the original object, even if the
  binding has exhausted it. Later parameter defaults and the function
  body share those same fields.
- A fixed binding of width `n` asks for up to `n + 1` items. It consumes
  ignored fields and checks the outer width before unpacking any
  nested fields, left to right. Too few or too many items raise
  `ValueError`. A noniterable usually raises `TypeError`. Other
  Python errors propagate. A failed binding can consume part of an
  iterator, including the first excess item.
- For variable-width data, use `for (inputs, ..features, labels) in loader`.
  Each row must have at least two items. `features` is a `PyObject`
  holding a fresh Python list of the intervening items. A row with
  just inputs and labels gives an empty list. The tensors keep their
  identity and gradients. For a tensor shape, `let (..batch, time, width) = tensor.shape;`
  collects the leading dimensions.
- Use a rest only on a finite iterable. Even `..` and `.._` exhaust
  the source. The list can grow as large as the remaining input.
  Python may ask the iterator for a length hint. Errors propagate.
  A rest accepts at most 255 fields to its left.
- Conditional bindings and `match` cannot unpack a Python iterable.
  A [typed tuple result](#check-list-and-tuple-results) follows
  the usual Goo tuple rules. See [RFC 0211](../rfcs/0211-python-unpacking.md)
  and [RFC 0235](../rfcs/0235-python-rest-bindings.md).

## Read Python type information

Goo can infer direct calls from an existing `.pyi` file or from
annotations in a Python module. A small example uses the existing
`math` module. Save this as `math.pyi` beside `main.goo`.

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

`goo run main.goo -t python` and `goo run main.goo -t native`
both print `10`. Try `math::isqrt(n: 81)` to see a diagnostic for
a positional-only argument.

### Use an installed library

Set `type_paths` in the package's `Goo.toml`. List directories
containing importable modules. For an installed PyTorch, give the
directory that contains `torch/`. Use the path for your environment.

```toml
[python]
type_paths = ["stubs", ".venv/lib/python3.14/site-packages"]
```

PyTorch declares `eval() -> Self` on `Module` and `forward` on
`Linear`. Here `layer.eval()` keeps the type `Linear`, so Goo can
infer `Tensor` for `y`. This program prints `6`.

```rust
use python::torch;
use python::torch::Tensor;
use python::torch::nn::Linear;

fn main() {
  let layer = Linear(3, 2, bias: false);
  let x = torch::ones([1, 3])$Tensor;
  let y = layer.eval().forward(x);
  y.sum().backward();
  let grad = layer.weight.grad;
  if grad is not None { println(grad.numel()); }
}
```

A module call such as `layer(x)` runs through PyTorch's hook machinery.
Its signature comes from `__call__` or a local `#[protocol(call)]`
declaration. A `forward` method only describes `layer.forward(x)`.
Use `layer(x)$Tensor` when only this call needs the check.

### Read attributes and properties

In the example above, Goo infers `Tensor` for `layer.weight` and
`bool` for `layer.training`. The weight keeps its Python identity,
including its gradient history. You can read `layer.eval().weight`
or test `if layer.training { ... }` directly.

The [attribute reader](../rfcs/0261-python-attribute-reads.md)
uses class field annotations, direct `self.field: Type` declarations
in `__init__` and return annotations on `@property` getters.
An inherited `Self` keeps the receiver type. Python still runs
the getter on every read and handles writes, including setters.
If a field contains a callable class instance, its `__call__`
can supply the signature for `model.layer(x)`.

Goo checks scalars, class references and fixed tuples on read.
An attribute annotated `list[int]` gives a [live list](#read-live-python-containers).
`model.history[0] = x;` updates the original list and a later read
checks the current integer. A `ClassVar`, a custom descriptor without
a usable annotation or a read from a `PyObject` remains dynamic.

### Read a live tensor gradient

With PyTorch's installed declarations, a plain `Tensor` gives you
`requires_grad: bool` and `grad: Tensor | None`. A parameter can
require gradients and still have none before the first backward
pass, after clearing, or when a layer was skipped. The same fields
are available on the parameters yielded by `named_parameters()`.

```rust
use python::torch::Tensor;
use python::torch::nn::Module;

pub fn gradient(p: Tensor) -> (bool, int, Tensor | None) {
  let grad = p.grad;
  let count = if grad is None { 0n } else { grad.numel() };
  (p.requires_grad, count, grad)
}

pub fn gradients(model: Module) -> [(str, bool, Tensor | None)] {
  [(name, p.requires_grad, p.grad) for (name, p) in model.named_parameters()]
}

type OnGradient = (str, Tensor) => ();

#[python(defaults)]
pub fn gradient_elements(model: Module, report: OnGradient | None = None) -> int {
  let mut total = 0n;
  for (name, p) in model.named_parameters() {
    let grad = p.grad;
    if grad is None { continue; }
    total += grad.numel();
    if report is not None { report(name, grad); }
  }
  total
}
```

Build the module as `client` and call it from Python.

```python
import torch
import client

p = torch.nn.Parameter(torch.tensor([2.0, 3.0]))
model = torch.nn.Module()
model.weight = p
model.unused = torch.nn.Parameter(torch.ones(1))
assert client.gradient(p) == (True, 0, None)
p.square().sum().backward()
trainable, count, grad = client.gradient(p)
assert trainable and count == 2 and grad is p.grad
torch.testing.assert_close(grad, 2 * p)
used, unused = client.gradients(model)
assert used[:2] == ("weight", True) and used[2] is grad
assert unused == ("unused", True, None)
seen = {}
assert client.gradient_elements(model) == 2
assert client.gradient_elements(model, None) == 2
assert client.gradient_elements(model, report=seen.__setitem__) == 2
assert list(seen) == ["weight"] and seen["weight"] is grad
p.grad = None
assert client.gradient(p) == (True, 0, None)
assert client.gradient_elements(model) == 0
```

The [optional reporter](#accept-a-python-callback) receives the
current gradient by reference and skips absent gradients. Narrow
a local variable as above. Two reads of `p.grad` can produce
different objects. If the build has no PyTorch type
sources, the [epoch optimizer](../workloads/causal_epoch/src/optimizer.goo)
shows how to declare these fields locally.

### Infer layers from Python constructors

Goo also recognizes a direct assignment such as
`self.embedding = nn.Embedding(256, 32)` in a Python `__init__`.
The [original Python predictor](../examples/causal_epoch/host.py)
uses this form. Include the folder containing `host.py` and the
folder containing `torch/` in `type_paths`. At runtime Python must
also be able to import `host`, `torch` and [`causal_epoch`](../workloads/causal_epoch/README.md).

```rust
use python::host::BytePredictor;
use python::torch;
use python::torch::Tensor;

fn main() {
  let model = BytePredictor();
  let ids: Tensor = torch::tensor([[0, 3, 4]]);
  let weight = model.embedding.weight;
  let features = model.embedding.forward(ids);
  println(int(weight.numel()), int(features.numel()));
}
```

This prints `8192 96`. Goo infers `Embedding` for `model.embedding`
and `Tensor` for both the weight and the result of `forward`. The
same rule can follow several children, as in
`block.self_attn.out_proj.weight` on a PyTorch `TransformerEncoderLayer`.

Goo needs a single direct assignment to a known class. Factory
calls, shadowed names and competing writes stay dynamic. A subclass
inherits the inferred field with its initializer. Explicit annotations
take priority. The compiler reads the source without running the
constructor. Python still supplies the live child on every read.

If a replacement may belong to a different class, use a
[named view](#give-a-python-object-a-named-view) to describe the
shared behavior. [RFC 0268](../rfcs/0268-python-constructed-fields.md)
includes an example using only a local Python module.

### Use overloaded functions

Goo reads [`@overload` groups](../rfcs/0262-python-overloads.md)
in stubs and annotated implementations. For example, Python's
`operator.add` can have one signature for integers and one for
strings. With the [example stub](../rfcs/0262-python-overloads.md#guide),
`add(2, 3)` gives an `int` and `add("a", "b")` gives a `str`.

Goo checks which signatures fit the positional arguments, keyword
names, defaults and known types. A dynamic argument may fit several
signatures. If all remaining signatures give the same result, Goo
uses it. PyTorch's `layer.to(x)` can keep the layer type this way.
A conflict or no match leaves the call dynamic. An expanded call
such as `f(*args)` needs agreement across the whole group.
Python still chooses what to do at runtime.

For union arguments Goo checks up to 64 combinations. Two parameters
of type `int | str` allow four pairs. Overloads for two integers and
two strings leave the mixed pairs uncovered, so the call stays
dynamic. The same applies when the count exceeds 64 or when a list
with mixed elements could fall between two signatures.

### Handle optional and union values

Python's `Optional[Tensor]`, `Union[Tensor, None]` and `Tensor | None`
all give Goo the type `Tensor?`, also written `Tensor | None` or
`Option<Tensor>`. Use an immutable local and
test it before using a tensor method. With [installed PyTorch
annotations](#use-an-installed-library), this also works for
`weight` inherited by `CrossEntropyLoss`.

```rust
use python::torch::nn::CrossEntropyLoss;

fn weight_count(criterion: CrossEntropyLoss) -> int {
  let weight = criterion.weight;
  if weight is None { return 0n; }
  int(weight.numel())
}
```

When the source is dynamic and `Tensor` is imported, write
`let grad = parameter.grad$(Tensor | None);` for a checked read.
The parentheses make the union part of the type. A [runnable
standard library example](../rfcs/0263-python-union-types.md#guide)
uses the same guard with `re.search`.

Both Python targets accept and return a plain value at the boundary.
A Python caller supplies a tensor or `None` to a `Tensor | None`
parameter. A returned tensor keeps its Python identity. This works
in callbacks and in typed lists, fixed tuples and dictionaries with
string keys. Containers that need tag conversion can be copied.

Goo first matches an exact built-in kind. A `bool` stays distinct
from an `int`. If no built-in matches, precisely one imported class
must match. A missing or ambiguous match raises `TypeError`.
[Checked unions](../rfcs/0263-python-union-types.md) exclude
`i32 | int`, `PyObject | str` and alternatives with the same
container kind, such as `[int] | [str]`. If a Python annotation
contains an unsupported member, that position stays dynamic.

A [transparent enum](language.md#transparent-enums) uses the same
boundary checks as its payload union. With
`#[transparent] enum Input { Text(str), Data(bytes) }`, a Python caller
passes a `str` or `bytes` directly. A parameter of type `Input?` also
accepts Python `None`. The same conversions apply to checked bindings,
`$Input` and callbacks. The alternatives must be distinguishable in
Python. For example, a `Small(i32)` and a `Big(int)` have distinct
Goo types but both use the same Python class. A recursive enum can
appear in a public Goo signature. A checked Python interface needs a
finite representation, so expose a conversion to a supported type.

### Choose a source of types

| Situation | Write |
| --- | --- |
| The library has a usable annotation | `let y = layer.forward(x);` |
| The library has incomplete types for a repeated call | [A file-local `#[pyi]` signature](#describe-python-calls-with-pyi) |
| Two objects of the same class have different members | [A named Python view](#give-a-python-object-a-named-view) |
| One result needs a check | `let y = layer.forward(x)$Tensor;` |
| The Python object is a callable selected at runtime | [`let f = layer.forward$((Tensor) => Tensor);`](#save-a-checked-python-callable) |
| A value needs conversion | `let n = value.as::<int>();` |

The compiler searches `stubs/`, the package directory and `src/`
in order. For a standalone file, its directory takes the place of
the package directory. Each local dependency has its own search
paths. `type_paths` replaces the list and accepts paths relative
to that package's manifest or absolute paths. Set `type_paths = []`
to disable discovery. Goo reads these files without executing Python.
Choose the runtime interpreter and its import path separately. The
paths and type files stay out of wheels.

In the first matching directory a `.pyi` file takes priority over
`.py` for the whole module. Goo also looks for separately installed
stubs such as `jsonpointer-stubs/__init__.pyi` before reading the
implementation. Argument diagnostics can point to the defining file,
including through an alias or a re-export. A local `#[pyi]` signature
takes priority for that operation in its file.

- Goo checks names, positional-only and keyword-only arguments,
  defaults and known parameter types. Python binds variadic or
  expanded arguments. Python `int` inputs accept both `int` and `i32`.
  A dynamic argument keeps its Python identity. A class parameter
  checks the instance, including a known subclass or a re-export.
  An optional class parameter applies that check to the object
  and accepts `None` directly.
- Results can be scalars, `None`, `bytearray`, class references,
  fixed tuples, [live lists, dictionaries and sets](#read-live-python-containers),
  [Python `TypedDict` references](#read-a-python-typeddict), [iterators](#keep-python-iterator-items-typed)
  and supported unions. Goo validates a known result at runtime.
  An outdated annotation can fail there.
  Use [`PyObject::attempt`](#recover-from-python-exceptions) to
  handle that error.
- Goo looks up inherited methods in [Python's method resolution
  order](../rfcs/0260-python-inherited-methods.md). `Self` follows the
  receiver. A named base class stays that base class. An untyped
  override hides the base signature. If a base is missing or the
  order is uncertain, only direct declarations are usable.
  A stub can name `type` or an [empty metaclass stub](../rfcs/0277-python-metaclass-stubs.md)
  directly derived from it. A custom metaclass with methods still
  leaves inherited members dynamic. Scalar annotations can pass
  through named and unambiguous star re-exports.
- Unsupported annotations such as `Any` leave that position
  dynamic. An unknown result is a `PyObject`. Missing files, syntax
  the reader cannot parse, ambiguous overloads and
  decorated functions can also leave a call dynamic. See
  [RFC 0259](../rfcs/0259-python-type-sources.md) for the supported subset.

## Describe Python calls with `#[pyi]`

Use a signature to tell Goo what an imported Python library accepts
and returns. You can also declare the type of an attribute read.
For example, this file reads a PyTorch layer's weights and calls
the layer in two ways.

```rust
use python::torch;
use python::torch::Tensor;
use python::torch::nn::Linear;

#[pyi]
impl Linear {
  weight: Tensor;
  fn forward(self, input: Tensor) -> Tensor;

  #[protocol(call)]
  fn apply(self, input: Tensor) -> Tensor;
}

fn main() {
  let layer = Linear(3, 2);
  let x = torch::ones([1, 3])$Tensor;
  let weight = layer.weight;
  assert(weight is (layer.weight));
  let y = layer.forward(x);
  let z = layer(x);
  println(bool(torch::equal(y, z)));
}
```

Goo infers `Linear` for `layer` and `Tensor` for `y` and `z`. A direct
call to `forward` reads that Python method. `#[protocol(call)]`
describes what happens when you invoke the object itself. No `apply`
attribute is installed or called. Use `layer(x)` when the library
runs hooks on the module call.

- [`weight: Tensor;`](../rfcs/0265-python-attribute-signatures.md)
  checks each read of `layer.weight`. It follows replacements and
  preserves the live tensor and its gradient history. Assignments
  still go to Python. Declare `history: List<float>;` to keep
  a live Python list and check the individual entries as you read them.
- Add `fn new(in_features: int, out_features: int, bias: bool = ...) -> Self;`
  to check the constructor arguments. Without `new` the constructor
  still has its class result. Goo can read the parameters from
  `__init__` if available. Otherwise Python checks them.
- Omit an input type when Python should interpret that argument.
  For example, `fn reshape(self, _) -> Self;` accepts a dimension,
  a tuple or a live Python shape. Goo still checks the number of
  arguments and the result. An explicit `PyObject` input requires
  an existing Python reference.
- A parameter named `_` accepts a positional argument only. Put
  `*` before keyword-only parameters. In
  `fn to_numpy(self, *, allow_copy: bool = ...) -> Array;` the
  caller can write `s.to_numpy()` or `s.to_numpy(allow_copy: false)`.
  Goo rejects `s.to_numpy(false)`. Use `= ...` to leave that default
  to Python. With dynamic `*` or `**` expansion, Python checks the
  argument list.
- A free signature such as `#[pyi] fn math::isqrt(_: int) -> int;`
  describes a member of an imported module. Write
  `#[pyi] fn root(_: int) -> int = math::isqrt;` to give it a local
  name at the same time. Either form also types calls through other
  aliases of the same import path in this file.
- Declarations apply throughout the file, in any order. A different
  file can make dynamic calls to the same library. Normal variable
  shadowing still applies. A signature introduces no executable body.
- The runtime checks the return value of every declared call. Omit
  the return type to discard it. Use `PyObject` to keep an unknown
  result. A method without a signature stays dynamic. Check a single
  result [with a suffix](#check-a-single-result).

A signature such as `fn recurrent(self, _: Tensor) -> (Tensor, Tensor);`
in a `#[pyi] impl Module` also works for a callable child. The
expression `model.recurrent(features)` calls the current child with
its hooks and checks the pair it returns. This declaration applies to
every `Module` in the file. Reading `model.recurrent` alone still
gives a `PyObject`.

The [standard-library example](../rfcs/0257-python-call-signatures.md#guide)
works without PyTorch. For a reusable Goo function that takes
positional arguments to Python, use a binding.

## Give a Python object a named view

Two models built from `nn.Module` can have different children.
Use a [named view](../rfcs/0266-named-python-views.md) to describe
the members of one model. This example prints `8192`, the number
of elements in the embedding's weight tensor.

```rust
use python::torch::nn::{Module, Embedding};
use python::torch::Tensor;

#[pyi]
pub type Predictor: Module {
  embedding: Embedding;
}

#[pyi]
impl Embedding {
  weight: Tensor;
}

fn main() {
  let model = Module()$Predictor;
  model.embedding = Embedding(256, 32);
  let weight = model.embedding.weight;
  println(int(weight.numel()));
}
```

`Module()$Predictor` checks the Python class. You can register the
embedding afterward. Each `model.embedding` reads the current layer
and checks it against `Embedding`. A missing child raises Python's
usual attribute error. A replacement of the wrong class raises
`TypeError` when read. Neither check copies the object.

- A function returning `Predictor` gives its Goo callers the same
  member signatures. Import a public view like any other type.
  The `impl Embedding` in this example only applies in this file.
  To share the weight signature too, give the child its own view.
- Declare methods, [literal keys](#declare-python-keys-in-goo),
  `#[protocol(call)]`, [`#[protocol(getitem)]`](#read-python-items-by-key)
  and [`#[protocol(iter)]`](#keep-python-iterator-items-typed) as in a `#[pyi] impl`.
  A view's signatures take priority over file-local class signatures,
  then library annotations. `Self` in the view and Python's
  `typing.Self` keep the view. A signature that names `Module`
  explicitly returns the underlying class.
- You can pass `model` as a `Module` or `PyObject`. Use `$Predictor`
  to select this view from a `Module` or a different view. It creates
  no Python subclass. Two views of `Module` can coexist in Goo, but
  a checked Python union cannot tell them apart by class.

The [byte predictor](../workloads/byte_predictor/src/model.goo)
returns a `BytePredictor` with a view for each kind of child.
[Another Goo package](../workloads/byte_predictor/README.md#call-the-model-from-another-goo-package)
can read `model.embedding.weight` and call `model(**batch)` without
repeating any declarations. The caller gets the original parameter
and can still backpropagate through the logits.

## Accept a Python callback

Give a public parameter a Goo function type. Python can supply a
function, a bound method or an object with `__call__`. The module
checks callability before running defaults or entering the body.
An ordinary Goo caller passes a function or a closure directly.

```rust
pub fn transform(rows: [int], step: (int) => int) -> [int] {
  rows.map(step)
}
```

Build the module as `client` on either Python host.

```python
import client

assert client.transform([-2, 3], step=abs) == [2, 3]
assert client.transform([1, 2], lambda n: n * 2) == [2, 4]
```

Goo passes the callback arguments positionally. It checks every
result with the [saved callable rules](#save-a-checked-python-callable).
For example, returning `True` from `step` raises `TypeError` because
`int` requires an exact Python integer. A callback returning `()`
discards a successful Python result. Python exceptions propagate
to the caller.

The [mixed batch reader](../workloads/byte_predictor/README.md#read-mixed-batches-with-typeddict)
uses `type Report = (str, Tensor | None, Tensor) => bool;`.
The callback gets the original tensors and can stop the loop
by returning `False`. [RFC 0278](../rfcs/0278-python-callable-parameters.md)
covers direct function parameters. For the reverse direction,
[expose a Goo callback to Python](#pass-a-goo-callback-to-python).

To disable reporting with `None`, use `report: Report | None` and
guard the call with `if report is not None`. The parameter is still
required. Add `#[python(defaults)]` and `= None` to allow omission
as in the [gradient example](#read-a-live-tensor-gradient). Omitting
the argument or passing `...` runs its default. Explicit `None`
always skips that initializer.

[RFC 0279](../rfcs/0279-python-optional-callbacks.md) covers one
function type paired with `None` directly on a parameter. Containers
of functions and unions of several signatures need an explicit
conversion. The [causal epoch](../workloads/causal_epoch/README.md#updates-and-validation)
keeps a `PyObject` at the public boundary so workers can coordinate
setup errors. Its optimizer stores the checked hook as `OnUpdate | None`.

## Save a checked Python callable

Attach a Goo function type to a Python method or other callable
when you want to keep it as a value.

```rust
use python::math;

fn main() {
  let root = math::isqrt$((int) => int);
  println([4n, 9n, 25n].map(root));
}
```

This prints `[2, 3, 5]`. The suffix checks callability immediately
and keeps the selected object alive. The function takes positional
arguments. Goo checks their types and validates the result each time
Python returns. A wrong argument count in Python or an unexpected
result can still raise at invocation. Use `PyObject::attempt` around
the operation to handle a failure.

For instance, `let forward = layer.forward$((Tensor) => Tensor);`
captures the current bound method. Checking
`layer$((Tensor) => Tensor)` instead captures the module call, including
its hooks. Both forms preserve autograd. Use a
[signature declaration](#describe-python-calls-with-pyi) to type
repeated direct calls with keyword arguments.

## Declare a typed Python function

Use a Goo signature when several callers depend on the same Python
interface. For example, this program maps a Python function over a
Goo list and passes the result to another Python function.

```rust
use python::math;
use python::builtins::len as py_len;

fn main() {
  let scores = [9.0, 16.0, 25.0].map(root);
  println(count(scores), scores);
}

fn root(x: float) -> float = math::sqrt;
fn count(values: [float]) -> i32 = py_len;
```

Run with `goo run file.goo -t python` or `goo run file.goo -t native`.
Both print `3 [3.0, 4.0, 5.0]`. Calling `root("9")` fails at compile
time. If you change the result of `root` to `i32`, the first call
raises `TypeError` because `math.sqrt` returns a Python float.

Import the target in the declaring file. A selected member like
`math::sqrt` is looked up on each call. A directly imported name
like `py_len` keeps the object bound at module load. The compiler
checks the Goo signature without importing Python, so the installed
library must still accept the call at runtime.

Use ordinary Goo visibility, aliases, overloads and default arguments.
Each parameter supplies one positional Python argument, even a pattern
that unpacks a tuple. A call such as `root(x: 4.0)` uses the Goo
parameter name. For Python keyword arguments, write a Goo body and
call the Python function directly. Bindings must be non-generic and
carry no attributes.

| Declared result | Python return |
| --- | --- |
| `PyObject` | Any object, preserving identity and tensor gradient history |
| Imported Python class | An instance of the class, preserving subclasses and identity |
| Omitted or `()` | Discard the value after a successful call |
| `None` | Only `None` |
| `i32` | Exact `int` from −2,147,483,648 through 2,147,483,647 |
| `int`, `bool`, `float`, `complex`, `str`, `bytes` | Exact corresponding built-in |
| `bytearray` | Exact built-in, copied into a snapshot |
| `[T]`, tuple | [Built-in list or fixed-length tuple with checked elements](#check-list-and-tuple-results) |
| `dict<str, T>` | [String dictionary with checked values](#check-string-dictionaries) |
| `List<T>`, `Dict<K, V>`, `Set<T>` | [Python class on entry and each item on read](#read-live-python-containers) |
| `A \| B` | [A value matching a supported union member](#handle-optional-and-union-values) |

The scalar and snapshot checks require exact built-ins. A matching
[shared Goo dictionary](#share-a-goo-dictionary-with-python) also
passes the dictionary check. Live Python containers accept subclasses.
Python `True` is a valid `bool` and fails both
integer signatures. Excessive integer magnitudes, UTF-8 lengths or
binary lengths raise `OverflowError` at the [scalar limits](../rfcs/0012-scalar-expansion.md).
Text must be encodable as UTF-8. Python exceptions propagate through
`with` blocks as usual.

The [trainer](../workloads/byte_lm/src/main.goo) checks the clock's
`float` return and requires `torch.set_num_threads` to return `None`.
It discards the generator returned by `torch.manual_seed`. See
[RFC 0165](../rfcs/0165-typed-python-bindings.md) for scalar results.

## Check list and tuple results

Use the Python function's actual return shape in a binding. In this
example, `rows` accepts integer tokens in nested lists. `locate`
requires a tuple with two integers. Both functions can appear
after their first call.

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

This prints `3 1 99` and then `true`. A Boolean in the second batch
produces a `TypeError` in `Result::Err`. A function returning `[[i32]]`
directly propagates the error to the caller.

- Use the exact built-in list or tuple at each level. Each list
  holds up to 4,194,304 elements. Check fields in order. A wrong
  type or tuple length raises `TypeError`. A list above the limit
  or an integer outside the declared range raises `OverflowError`.
- Typed list and `bytearray` fields become independent snapshots,
  including when they came from the same Python object twice.
  Keep a `PyObject` field to retain a reference, for instance to
  a live tensor. A `None` field requires Python `None`. Use `()`
  only for discarding the entire return value.
- Results require an in-range `i32` on both hosts. The
  [bytecode parameter rules](#check-list-and-tuple-inputs) still
  wrap incoming `i32` arguments to 32 bits.

The trainer checks [checkpoint parameter names](../workloads/byte_lm/src/inference.goo)
as `[str]`. For a generated row of token IDs the binding
`fn token_ids(row: PyObject) -> [int] = Tensor::tolist;` uses
`use python::torch::Tensor;`. That call materializes each ID on
the host. Keep batches on the original device when a tensor operation
can use them directly. See [RFC 0194](../rfcs/0194-python-sequence-results.md).

## Share a Goo dictionary with Python

Pass a dictionary directly when Python needs to record its progress.
Here `worker.py` increments the same counter that Goo reads.

```python
def step(state: dict[str, int]):
  assert isinstance(state, dict)
  state["steps"] += 1
```

```rust
use python::worker;

fn main() {
  let state: dict<str, int> = {"steps": 0};
  worker::step(state);
  println(state["steps"]);
}
```

Both Python hosts print `1`. Python can keep a reference and edit the
same table later. Assignment, `update`, `setdefault` insertion and `|=`
check keys and values. For example, `state["steps"] = True` raises
`TypeError`. A bulk update may already have inserted valid entries.
Calling `dict.__setitem__` directly can skip the write check. Goo
checks lookups and entry iteration before using the result.

The object is a `dict` subclass. Libraries that require
`type(state) is dict` can reject it. Use `dict(state)` in Goo for an
independent table. `state.insert("steps", 2)` also returns a new table
and leaves the previous one alone.

Within a process, all aliases see Python writes. Sending a batch from
a [PyTorch worker](../workloads/byte_predictor/README.md#consume-a-pytorch-dataloader)
uses pickle. The receiver gets a plain Python dictionary and can
read it without importing the generated Goo class. Repeated references
in the message still refer to one table on the receiving side.

All Goo dictionary keys work. Values can be scalars, Python references,
containers, ranges, memory views and supported unions. A `dict<str, int?>`
stores plain Python integers and `None`. A `dict<str, int | str>` can
store both a count and a file name. Passing a `dict<str, int>?` keeps
the same table when present.

The dictionary stays shared. The field type determines what happens
when you store or read a value.

| Field type | What a typed Goo read returns |
| --- | --- |
| `dict<str, int>` | The nested shared dictionary |
| `[int]`, `set<int>`, `frozenset<int>`, `bytearray` | A checked snapshot of the current contents |
| `range` | A range whose endpoints, step and length fit in `i32` |
| `memoryview` | The visible bytes of a one-dimensional `B` view, in order, with its read-only flag |
| [`List<int>`, `Set<int>`, `Dict<str, int>`](#read-live-python-containers) | The original Python object |

For example, a Python helper can add a tag to `state["tags"]`. If
the field has type `set<str>`, a previous Goo read keeps its old
contents. If it has type `Set<str>`, the earlier reference sees the
addition too. See [RFC 0305](../rfcs/0305-shared-python-dictionaries.md).

## Check string dictionaries

A Python record with a shared value type can use `dict<str, T>`.
Both Python hosts support these dictionaries in bindings, callback
signatures and ordinary exports.

```rust
use python::{PyObject, json, builtins as py};

type Record = dict<str, str>;

fn read(text: str) -> Result<[Record], PyObject> = json::loads;

fn lengths(row: Record) -> dict<str, i32> {
  {key: value.len() for (key, value) in row.items()}
}

fn main() {
  let Result::Ok(rows) = read("[{\"prompt\":\"sky\",\"completion\":\"blue\"}]") else { return; };
  let sizes = py::map(PyObject::callback(lengths), rows);
  println(str(py::next(sizes)));
  println(read("[{\"prompt\":7}]").is_err());
}
```

This prints `{'prompt': 3, 'completion': 4}` and then `true`.
The typed binding reports a number in a string field through
`Result::Err`. Check required names such as `"prompt"` separately.
Use a [Python `TypedDict`](#read-a-python-typeddict) or
[declare the keys in Goo](#declare-python-keys-in-goo) for live fields
with different known types. Use [`Mapping<str, T>`](#read-a-live-python-mapping)
for live values selected by computed names or `dict<str, PyObject>`
for a snapshot of dynamic fields.

- Use a built-in `dict` with built-in `str` keys. Goo checks entries
  in insertion order and checks each key before its value. Lists,
  tuples and more string dictionaries can appear inside one another.
  Validation requires no user iteration, equality or conversion hooks.
- Checked binding results and [callbacks](#receive-a-batch-and-report-a-bad-row)
  apply the same [field checks](#check-list-and-tuple-results) and
  4,194,304 entry limit per input dictionary. Plain Python dictionaries,
  lists and byte arrays become independent snapshots at a checked Goo
  boundary. A matching shared dictionary can pass through unchanged.
  Live Python types and `PyObject` keep their original objects.
- Ordinary exports use [parameter conversions](#check-list-and-tuple-inputs),
  including `i32` wrapping. In a package using Python, a plain Python
  dictionary becomes a checked Goo table on both hosts. A matching
  Goo dictionary from the same module keeps its identity. Checking all
  entries in a plain dictionary costs time and temporary storage.

See [RFC 0199](../rfcs/0199-python-dictionaries.md) and the
[shared record checks](../tests/fixtures/python_dictionaries.py).

## Check a PyTorch tensor

Use `use python::torch::Tensor;` and `value$Tensor` for the class
check. This preserves views, devices, parameter subclasses and the
autograd graph. To constrain dtype or shape, add an explicit check.

The optional [tensors package](../packages/tensors/README.md) checks
the dtype of a `PyObject` and keeps the same object in a Goo
`Tensor<D>`. For example, `int64(data)!.require_shape([-1n, 4n])`
requires a matrix of 64-bit integers with four columns. Handle a
`TensorError` at the boundary and use `Tensor<Int64>` in the rest of
the package. The `raw` field passes the original object back to Python.

Run `goo run workloads/tensor_inputs -t python` to try
[the example](../workloads/tensor_inputs/src/main.goo). The selected
Python environment needs PyTorch.

## Recover from Python exceptions

For one expression, write `#try(expr)` or `expr.#try()`. For example,
`json::loads(line).#try(ValueError)` returns a checked failure for
invalid JSON. Python subclasses such as `JSONDecodeError` match
`ValueError`. Inspect the original class with `e.name` or read
`e.message`. An unrelated exception continues to the next handler.

The [inline capture](language.md#capturing-a-runtime-exception) covers
the receiver, argument expressions, invocation and any result check inside
the operand. The expression runs once in the enclosing scope. A captured
Python exception keeps its identity, traceback and cause. A public
function that returns it as a checked error raises it for Python callers.

### Check a Python binding

Return `Result<T, PyObject>` from a binding to handle a failure at the
call site. For example, a corpus inspector can keep its Python JSON
decoder while using Goo's `!` operator for bad records.

```rust
use python::json;
use python::operator;
use python::PyObject;

fn parse(line: str) -> Result<PyObject, PyObject> = json::loads;
fn field_text(record: PyObject, key: str) -> Result<str, PyObject> = operator::getitem;

fn read_text(line: str) -> Result<str, PyObject> {
  let record = parse(line)!;
  field_text(record, "text")
}
```

Run the [complete inspector](../workloads/inspect_records.goo) from the
repository root. It prints the line number and exception class for each
bad record and counts normalized UTF-8 bytes in the remaining records.

```sh
goo run workloads/inspect_records.goo -t python
goo run workloads/inspect_records.goo -t native -- workloads/byte_lm/train.jsonl text
```

The sample prints `3 accepted, 0 rejected, 41 training bytes` on both
hosts. You can pass a file and a field name after `--`. This preview uses
Python's JSON rules. The [trainer](../workloads/byte_lm/README.md) uses
Goo's JSON parser and stops on invalid input.

`Ok` holds the checked return. `Err` holds the original Python exception,
including its traceback. You can inspect it, map it to an application
error or pass it on. The protected work starts after the caller evaluates
arguments and defaults. It includes the member lookup, call and result
checks. A missing module still fails when the program loads.

The boundary catches what Python's `except Exception` catches.
`KeyboardInterrupt`, `SystemExit` and other exceptions outside that class
still propagate. An outer `with` sees an ordinary return for `Err`. To let
the manager handle an exception instead, use a direct binding. See
[RFC 0166](../rfcs/0166-python-results.md) for a runnable `!` example.

### Check a whole operation

Use `PyObject::attempt` to protect a sequence of Python operations,
including calls with keywords, field access and conversions. The
function takes no inputs. Capture the arguments you need inside it.

```rust
use python::{PyObject, json};

struct Batch { rows: int, }

fn parse(text: str) -> Result<Batch, PyObject> {
  PyObject::attempt(() => Batch { rows: int(json::loads(text)["rows"]) })
}
```

Here `Ok` holds a Goo structure. `Err` holds the original exception
if decoding, looking up `"rows"` or converting its value fails.
[Run the complete example](../rfcs/0248-python-attempt.md#guide) or
see the [model reader](../workloads/rotary_lm/src/llama_directory.goo)
for a file read with keyword arguments and a custom error message.

The function expression itself is evaluated first. For example,
`PyObject::attempt(open_file().read)` evaluates `open_file()`
before the handler starts when `read` is a bound Goo method. Use
`PyObject::attempt(() => open_file().read())` to include both
operations. For a Python callable `f`, write `() => f()`. Only a
Goo function can be passed directly.

A `with` inside the function handles failures before `attempt` sees
them. A `with` around `attempt` sees an ordinary return for a caught
error. The same exceptions propagate as for checked bindings.
If the function returns a Goo `Result`, both layers remain visible.
A validation error becomes `Ok(Err(message))`. See
[parallel checkpoint handling](../workloads/byte_lm/src/parallel_state.goo)
for a wrapper that converts Python errors to strings and uses `!`
to return the inner result.

## Pass a Goo callback to Python

Use `PyObject::callback` when a Python library takes a function. In
this program `nearest` returns a sorting key that remembers `goal`.
Python can keep the key and call it again after the sort.

```rust
use python::PyObject;
use python::builtins as py;

fn nearest(goal: i32) -> PyObject {
  PyObject::callback((n: i32) => abs(n - goal))
}

fn main() {
  let key = nearest(4);
  let order = py::sorted([5, 3, 9, 2], key: key);
  println(str(order));
  println(int(key(11)));
}
```

```text
[5, 3, 2, 9]
7
```

The adapter accepts a typed lambda, a named function or a bound method.
Choose an overload first with a type such as `let f: (i32) => i32 = score;`.
Passing a Goo function directly as `key: f` is an error. Write
`key: PyObject::callback(f)` instead.

Python must supply every argument positionally, including parameters
with defaults. Use `PyObject` to accept any Python value and keep its
identity. For `None`, `bool`, `i32`, `int`, `float`, `complex`, `str`,
`bytes` and `bytearray` the [typed result checks](#declare-a-typed-python-function)
apply to each argument. [Supported unions](#handle-optional-and-union-values)
use the same checks. The result can use the same types or `()`,
which returns Python `None`. An escaping Python exception reaches the
caller. The callback remains usable after a failed call.

Both Python hosts support calls from other threads in the same
interpreter. A callback keeps its imports and captured values alive.
Native code restores a copy of the captured Goo data for each call.
Keep large tensors as `PyObject` references. The
[training example](../workloads/byte_lm/README.md#scale-a-parameter-gradient)
uses one call per parameter gradient. For work per tensor element see
[numerical kernels](kernels.md).

### Call a Goo function by keyword

Use `PyObject::named_callback` when Python passes arguments by
name. Here the callback remembers two PyTorch modules. Registering
both as children makes their parameters visible to `model.parameters()`
and `model.state_dict()`.

```rust
use python::PyObject;
use python::torch::nn;

// Keep the embedding and projection registered with PyTorch. Capture
// the child modules so forward doesn't need to retain its own parent.
pub fn make_model(vocabulary: i32, width: i32) -> PyObject {
  let model = nn::Module();
  let tokens = nn::Embedding(vocabulary, width);
  let output = nn::Linear(width, vocabulary);
  model.tokens = tokens;
  model.output = output;
  model.forward = PyObject::named_callback((input_ids: PyObject, attention_mask: PyObject) => {
    let features = tokens(input_ids) * attention_mask.unsqueeze(-1);
    output(features)
  });
  model
}
```

Build the [example package](../tests/fixtures/keyword_model/src/model.goo)
in a Python environment with PyTorch using
`goo wheel tests/fixtures/keyword_model --out-dir target/wheels`.
[Install the wheel](#install-a-compiled-module), then run this client.

```python
import torch
import keyword_model

model = keyword_model.make_model(17, width=8)
batch = {
  "attention_mask": torch.tensor([[True, True, False]]),
  "input_ids": torch.tensor([[2, 6, 0]]),
}
scores = model(**batch)
assert scores.shape == (1, 3, 17)
scores[:, :2].sum().backward()
assert model.tokens.weight.grad is not None
```

The [training client](../tests/fixtures/keyword_forward.py) passes
this model to the [Goo epoch loop](../workloads/causal_epoch/README.md).
Keep the same child modules after creating a callback. It captures
their identities. To copy the model, create another one and load
its state dictionary.

- Pass an inline typed lambda, a direct function such as
  `PyObject::named_callback(score)` or a bound method such as
  `PyObject::named_callback(window.split)`. A bound receiver
  is already supplied. Without explicit callback defaults, every
  other argument is required, including parameters with a Goo default.
- A stored function value has no labels in its type. Wrap it with
  `PyObject::named_callback((value: i32) => f(value))` to choose
  a stable Python name.
- An unnamed pattern and everything before it remain positional-only.
  Use `pair @ (x, y)` to name the whole pair. The fields `x` and
  `y` are locals. Missing required arguments, duplicate arguments
  and unknown names raise `TypeError` before the body runs.
- `PyObject::callback` keeps its positional-only interface. Both
  forms use the same conversions, error handling and capture rules.
  See [RFC 0219](../rfcs/0219-python-keyword-callbacks.md).

### Give a callback default arguments

Register `PyObject::named_callback(score, scale: 2, offset: 3)`
for a function taking `value`, `scale` and `offset`. Python sees
`(value, scale=2, offset=3)` and can call `f(7)`, `f(7, 5)` or
`f(value=7, offset=1)`. Defaults must cover consecutive parameters
at the end. Each needs a public keyword name.

The [rotary decoder](../workloads/rotary_lm/src/decoder.goo)
accepts `model(input_ids=ids)` for an unpadded batch. Its Goo
registration uses the following form.

```rust
model.forward = PyObject::named_callback((input_ids: PyObject, attention_mask: PyObject) => {
  decoder.forward(input_ids, attention_mask)
}, attention_mask: None);
```

Goo evaluates the target first and the default expressions once,
in written order, when creating the callback. Each checked default
must have the parameter's Goo type. For a `PyObject` parameter,
use any [Python argument](#imports-and-values), including `None`.
Python callers can override a default with an explicit value, even
`None` or `Ellipsis`. A mutable Python object used as a default stays
shared across omissions. Use `None` and create the object inside the
callback when it should be fresh for each call.

See [RFC 0238](../rfcs/0238-python-callback-defaults.md) for a
runnable example. Native callbacks with defaults use Python's
`inspect` module at registration for signatures with ASCII names
that are valid Python parameters.

### Receive a batch and report a bad row

Use nested lists, fixed tuples or [string dictionaries](#check-string-dictionaries)
to accept structured input.
The [callback example](../rfcs/0196-python-batch-callbacks.md)
uses Python's `map` to keep a Goo function that splits token rows.

```rust
use python::PyObject;

fn split(row: [i32]) -> Result<([i32], [i32]), str> {
  if row.len() < 2 { return Result::Err("expected two tokens"); }
  Result::Ok((row[..row.len() - 1], row[1..]))
}

pub fn make_splitter() -> PyObject { PyObject::callback(split) }
```

In Python, `make_splitter()([2, 7, 4])` returns `([2, 7], [7, 4])`.
Passing `[True, 2]` raises `TypeError` before the body runs. An integer
outside the `i32` range raises `OverflowError`. Each input follows the
[checked sequence rules](#check-list-and-tuple-results), including the
4,194,304 element limit per list. Results can use these same shapes.
Lists and byte arrays are copied on the way in and out, even when a
field appears twice. `PyObject` fields preserve identity.

Passing `[2]` reaches the body and raises `ValueError("expected two tokens")`.
An outer `Result<T, str>` returns the success value or raises `ValueError`.
With `Result<T, PyObject>` an error carries the original exception
instance. A different object raises `TypeError`. A direct Goo call
keeps its `Result`. The [same convention](#return-a-checked-error-to-python)
applies to ordinary exported functions.

## Python names that are Goo keywords

Write a Python attribute or a named argument with its original spelling,
even if the same word is reserved in a Goo declaration. This applies to
members selected through an imported Python value as well.

```rust
use python::re;
use python::types::SimpleNamespace;

fn main() {
  let token = SimpleNamespace(type: "word", match: "goo");
  let pattern = re::compile("[a-z]+");
  println(str(token.type));
  println(str(pattern.match(token.match).group()));
}
```

This prints `word` and `goo`. You can also call
`re::match("[a-z]+", token.match)`. To import a keyword directly,
give it a local name with `use python::re::match as match_start;`.
The same applies to module names, for example `use python::enum as kinds;`.
Ordinary Goo bindings still reject `let type = ...;`.

The [mixed-precision workload](../workloads/byte_lm/src/model.goo)
passes `inputs.device.type` to PyTorch. Use `getattr` from
`python::builtins` when the spelling comes from runtime data.

## Use a Python context manager

Use `with` to close a file, temporarily disable gradient recording or
select a CUDA stream. When the manager expression produces a `PyObject`,
Goo follows Python's `__enter__` and `__exit__` protocol. Write
`with stream = StringIO() { ... }` to bind the result of `__enter__`.
Keep a separate reference to the manager if you need it after cleanup.

```rust
use python::io::StringIO;

fn main() {
  let source = StringIO("first\nsecond\n");
  with reader = source {
    println(str(reader.readline().strip()));
  }
  assert(bool(source.closed));
}
```

This prints `first`. The immutable `reader` binding exists only in the
block. When you only need the scope, write `with torch::no_grad() { ... }`.
Like a loop body, the block ends in unit or transfers control. A return
or loop transfer closes every scope it leaves, innermost first.

On a Python exception, the manager can suppress that exception and
continue after the block. For this reason a function returning a value
still needs a result after a Python `with` block, even when the body contains
an unconditional return. [RFC 0148](../rfcs/0148-python-contexts.md)
shows a working example with `contextlib.suppress`. Asynchronous
managers are outside this interface.

You can nest Python managers and [Goo managers](language.md#context-managers).
If a Python manager suppresses an error inside a Goo block, execution
resumes there with the Goo manager still active.

To let a Goo manager handle Python exceptions, declare its
[exit status](language.md#handling-a-runtime-exception-in-exit) as
`Result<(), Exception>`, `Result<(), PyObject>` or a narrower type
such as `Result<(), LookupError>`. A matching Python exception becomes
`Err(error)` with the original object. Unmatched exceptions skip that
hook. Return `Ok(())` to recover or `Err(error)` to propagate a checked
failure. Use `Outcome<E>` to distinguish an escaping Python exception
from a returned Goo error.

Interrupts such as `KeyboardInterrupt` bypass status hooks. An
unconditional `exit(self)` runs during unwinding, including for
interrupts. A new exception raised by cleanup follows Python's usual
chaining rules.

You can put both kinds of managers in one header. The
[CUDA training loop](../workloads/byte_lm/src/steps.goo) uses
`with side = warmup, cuda::stream(side) { ... }`. The second
manager receives the first manager's stream. PyTorch restores the
original stream first. The Goo manager then makes that stream wait
for any updates queued before a failure.

The [rotary decoder](../workloads/rotary_lm/src/generation.goo)
uses the same form to scope the random generators, gradient mode,
autocast and individual module training flags. A suppressed exception
leaves the combined statement after the enclosing exits have run.
Use separate nested blocks to run code after an inner manager exits
while the outer one is still active.

When a generic manager leaves its result type completely open, a
package that imports Python still supplies the `PyObject` hint. To
choose a Goo manager explicitly, give the result a type or supply the
function's type arguments.

## Import Goo from Python

Build the [numbers library](../examples/numbers/src/lib.goo) with
`goo build examples/numbers -t python`. Its [Python host](../examples/numbers/host.py)
loads the generated module and calls public functions. The same interface
accepts a `PyObject` argument from Python and can return it unchanged.
The [target guide](targets.md#call-a-library) covers scalar checks, public
names and aggregate layouts. See [RFC 0141](../rfcs/0141-python-imports.md)
for the import rules.

If you build a `.pyc` and a `.so` with the same module name, use
different `--out-dir` directories and put only the desired directory
on `PYTHONPATH`. An older extension in the same directory can shadow
fresh bytecode. Check `module.__file__` to see which artifact Python
loaded. The [validation example](../workloads/byte_lm/README.md#evaluate-held-out-text)
shows how to select a bytecode build explicitly.

## Call a Goo function by name

Python callers can keep using the parameter names of an existing
function when moving its implementation into Goo. Build the
[numbers library](../examples/numbers/src/lib.goo) as
`goo_numbers.pyc` or `goo_numbers.so` and import it from the build
directory. Both targets accept the same calls.

```python
from inspect import signature
import goo_numbers

assert str(signature(goo_numbers.gcd)) == "(a, b)"
assert goo_numbers.gcd(b=24, a=54) == 6
assert goo_numbers.gcd(54, b=24) == 6
assert goo_numbers.gcd(54, 24) == 6
```

Python uses `=` for keywords. Use the labels declared in Goo.
`goo_numbers.gcd(54, a=24)` repeats `a` and raises `TypeError`.
Supply every argument once. An export can opt into [per-call defaults](#offer-defaults-to-python-callers).
When changing a public parameter name, check Python clients as well
as [named calls in Goo](language.md#named-arguments).

The outer name in `pair @ (x, y)` accepts `pair=`. Pass a value
positionally for `_` and for an unnamed pattern, along with every
parameter before it. For example, call
`fn shift(x: i32, _: i32, amount: i32)` as `shift(1, 0, amount=4)`.
`inspect.signature` shows a `/` after this positional prefix.

Use `**{"class": 3}` for a parameter that is a reserved Python word.
Use exact spelling for Unicode labels. For consistent introspection
on both targets, choose ASCII names that are valid Python identifiers.
[Callbacks](#pass-a-goo-callback-to-python) and
[kernel inputs](kernels.md#call-a-kernel-from-python) stay positional.
See [RFC 0183](../rfcs/0183-python-keyword-arguments.md).

## Check list and tuple inputs

Both Python targets check a list element or tuple field against its
declared Goo type before running the body or an omitted default. A
list parameter requires a built-in list. For a tuple, use a built-in
tuple with exactly the declared number of fields.

```rust
pub fn sizes(batches: [(str, [int])]) -> [i32] {
  [ids.len() for (_, ids) in batches]
}

pub fn coordinates(row: (i32, int)) -> (i32, int) { row }
```

Build this as a module named `rows`. A boolean is a distinct Goo
type, so even a function that only reads lengths rejects `[True]`
in a field declared as `[int]`.

```python
import rows

assert rows.sizes([("train", [3, 4]), ("test", [])]) == [2, 0]
assert rows.coordinates((2**32 + 1, 2**80)) == (1, 2**80)
try:
  rows.sizes([("test", [True])])
except TypeError:
  pass
else:
  raise AssertionError("expected an invalid token")
```

`int` keeps all bits. `i32` wraps at 32 bits even in a nested field.
The bytecode wrapper keeps existing list and tuple objects when
nothing changes. It copies only the containers along a path where an
integer needs wrapping. An extension takes snapshots of Goo lists
and tuples. Use a [live Python list](#read-live-python-containers),
[sequence](#read-a-live-python-sequence) or `PyObject` when a caller
needs to keep object identity in both modules.

Each call can scan the full sequence. Send a whole batch once when
possible. For large numeric arrays that should stay in existing
storage, [check a tensor](#check-a-pytorch-tensor) or use a
[kernel](kernels.md). For bytecode-only layouts such as records or
dictionaries with non-string keys, the caller still supplies the correct internal fields
or entries. See [RFC 0189](../rfcs/0189-python-sequence-inputs.md)
and the [shared tests](../tests/fixtures/python_sequences.py).

## Offer defaults to Python callers

Use `#[python(defaults)]` on a public function when Python clients
should be able to omit optional arguments. The compiler checks the
default expressions in the declaration's scope. Bytecode modules and
native extensions evaluate missing values on each call.

```rust
#[python(defaults)]
pub fn limit(start: i32 = 0, end: i32 = start + 16) -> i32 {
  end
}
```

With this function in a module named `schedule`, both builds support
the following calls.

```python
from inspect import signature
import schedule

assert schedule.limit() == 16
assert schedule.limit(5) == 21
assert schedule.limit(end=4) == 4
assert str(signature(schedule.limit)) == "(start=Ellipsis, end=Ellipsis)"
```

`Ellipsis` marks a computed default. An explicit `...` in an optional
slot also requests the default. `None` is a supplied value and fails
the integer check in this example. For an API that must receive `...`
as an ordinary optional `PyObject`, leave off the attribute and
require that argument.

Binding and the usual input conversions happen before any defaults.
Initializers run in order, skip supplied slots and can read earlier
values. An exception stops the call. A mutable initializer such as
`data: bytearray = b"goo"` gives each omitted call its own array.
Importing the module and inspecting its signature run no initializers.

Choose a non-generic `pub fn` with a Goo body. Give every optional
slot a name and an expression default. A pattern can take a whole
argument name such as `pair @ (x, y)`. Methods, overloads, kernels,
tests and `using` parameters cannot opt in. Callbacks still take every
argument by position. See [RFC 0184](../rfcs/0184-python-default-arguments.md)
and [the installed trainer](../workloads/byte_lm/README.md#run-from-a-python-environment).

## Return a checked error to Python

Return `Result<T, E>` from a public function. A Goo caller can match
the result, [save it](language.md#saving-a-result) or use `!`.
Python callers receive `T` on success and an exception on failure.
This is automatic for bytecode, native extensions, bound methods and
callbacks, including when Goo infers the result type.

```rust
#[python(defaults)]
pub fn token_id(id: int, size: int = 256n) -> Result<int, str> {
  if id < 0 || id >= size {
    return Result::Err(f"token {id} outside vocabulary of size {size}");
  }
  Result::Ok(id)
}
```

Put this function in `tokens.goo` and run
`goo build tokens.goo -t python -o tokens.pyc`. From a matching
interpreter in the build directory, supply just the changed settings.

```python
import tokens

assert tokens.token_id(id=20) == 20
assert tokens.token_id(300, size=512) == 300
try:
  tokens.token_id(300)
except ValueError as error:
  assert error.args == ("token 300 outside vocabulary of size 256",)
else:
  raise AssertionError("missing token error")
```

| Goo error type | What Python receives |
| --- | --- |
| `str` | `ValueError(message)` |
| `NoneError` | `ValueError(error.message)`, for example `ValueError("n is None")` |
| `PyObject` | The original exception instance, or `TypeError` for a class or other invalid value |
| An error union | The exception for the active member |
| Another Python-compatible value | `ValueError(value)` with one argument, even for a tuple |
| A Goo record or enum | `ValueError` with the displayed error, or a message naming its type if it cannot be displayed |

Use `map_err` to choose a stable public message. Only the outer
`Result` is translated. A native extension still requires a
[supported success type](#compile-a-python-extension). A generated
stub shows `T`. Wasm and C callers receive the full `Result`.

An exception raised while evaluating a default or running the body
still propagates. Use a [checked Python call](#recover-from-python-exceptions)
to turn an incoming exception into a value you can inspect in Goo.
Returning that error as `PyObject` raises the same instance back to
Python. See [RFC 0187](../rfcs/0187-python-result-errors.md) and the
[shared client](../tests/fixtures/python_raises.py).

## Generate type declarations for Python callers

After moving a function into Goo, let Python tools read its signature
from a `.pyi` file. Generate the declarations from the same package as
the compiled module. This also works when the Python project uses a
wheel and keeps its stubs in a separate directory.

For example, save this as `client.py` in the repository root.

```python
from typing import assert_type
import goo_bpe

data = b"ababab"
vocab = goo_bpe.train(data, limit=258)
ids = goo_bpe.encode(data, vocab)
assert_type(vocab, bytes)
assert_type(ids, list[int])
assert goo_bpe.decode(ids, vocab) == data
```

Build the [tokenizer](../packages/bpe/README.md) and its stub. Use
the same import name for both. With mypy installed, check the client
and run it with a matching interpreter.

```sh
goo build packages/bpe -t python -o target/modules/goo_bpe.pyc
goo build packages/bpe -t pyi -o target/stubs/goo_bpe.pyi
MYPYPATH=target/stubs mypy --strict client.py
PYTHONPATH=target/modules python3 client.py
```

Try `goo_bpe.encode("ababab", vocab)`. The checker expects `bytes`
and reports the mistake before you run the client. The same stub
works with `goo build packages/bpe -t extension -o target/modules/goo_bpe.so`.

`goo check -t pyi` validates declarations without writing a file.
`goo build -t pyi` writes `build/<package>.pyi` by default, replacing
hyphens with underscores. Choose `--out-dir` for a different directory
or `-o` for a custom name, including a wheel's import name. The
generator only replaces files with its own first-line header. Rebuild
the stub whenever you change the public API.

Goo uses the Python argument names, positional-only prefix and
[exported defaults](#offer-defaults-to-python-callers). A
[checked error export](#return-a-checked-error-to-python) shows the
successful return type. A [method](#move-one-method-from-a-python-class)
includes the first argument and a `#[python(method)]` comment so
[a second Goo caller](#call-the-assigned-method-from-goo) can infer the
bound signature. See
[RFC 0288](../rfcs/0288-python-stub-output.md#guide) for an example.

- Dynamic inputs and results use `Any`. A named Python view exposes
  its underlying class. A view of `dict` can describe individual reads
  even when some fields are missing, so its declaration uses
  `dict[Any, Any]`. A Python `TypedDict` keeps its imported name.
- An argument whose name is a Python keyword gets a positional
  placeholder. A public function or constant needs a spellable name.
  The declarations cannot express every runtime restriction, such as
  exact built-in types or integer wrapping.
- Kernel inputs and results use `Any`. The optional `out` argument
  describes the native extension's extra calling convention. Use the
  scalar form for bytecode.

Other targets leave stubs alone. Single-module wheels retain their
existing layout. For an installed module, point the type checker at a
[local stub directory](https://mypy.readthedocs.io/en/stable/stubs.html).
Another Goo package can [read these declarations](#read-python-type-information)
from its `stubs/` directory.

## Install a compiled module

To migrate a whole training loop, the [epoch package](../workloads/causal_epoch/README.md)
accepts a Python model, optimizer, optional scheduler and data loader.
The [sample](../examples/causal_epoch/host.py) runs unchanged with
either kind of wheel.

Use `goo wheel` to move a module into an existing Python environment.
The installer only needs the wheel and any declared dependencies.
This example targets CPython 3.14. Its [manifest](../examples/numbers/Goo.toml)
names the wheel module `goo_numbers` to keep Python's standard
`numbers` module available.

```sh
goo wheel examples/numbers --out-dir target/wheels
python3 -m venv target/wheel_env
target/wheel_env/bin/python -m pip install --no-index target/wheels/goo_numbers-0.1.0-cp314-none-any.whl
target/wheel_env/bin/python -I -c 'import goo_numbers, numbers; print(goo_numbers.describe(97))'
```

The last command prints `97 is prime`. This wheel contains one
sourceless `.pyc`. The compiler can produce it without an interpreter.
If pip reports an unsupported wheel, match `--python-version` to the
installing interpreter. For example, `--python-version 3.13` produces
`cp313-none-any` bytecode for CPython 3.13.

When a [reachable function selects native](targets.md#choose-a-backend-for-one-function),
`goo wheel` includes the local libraries beside the bytecode. The
`1mixed` build tag distinguishes this platform wheel from a whole-module
extension. A mixed wheel with Wasm includes a private Wasmi host when
the compiler bundles one. Otherwise it depends on the
[installed host](#distribute-python-and-wasm). Install the wheel on a
compatible Linux system with the matching CPython version.
The [classifier example](../examples/mixed_pipeline)
shows a Python caller.

Use `-t extension` for a [compiled extension](#compile-a-python-extension)
on Linux x86-64, AArch64 or s390x. Build with Clang and headers
for the selected CPython release, with the GIL enabled. If the compiler
reports a header mismatch, set `GOO_PYTHON_CONFIG` to that release's
configuration tool. A native wheel needs a compatible system and
libraries. Its `linux` tag makes no manylinux compatibility guarantee.
Switching between two builds of one version requires a new environment
or `pip install --force-reinstall`.

```sh
goo wheel workloads/byte_lm --out-dir target/wheels
goo wheel workloads/train_ops -t extension --requires torch --out-dir target/wheels
```

Both commands record the PyTorch dependency for pip. The trainer
declares it in [Goo.toml](../workloads/byte_lm/Goo.toml). The
kernel library can work with ordinary CPU buffers without PyTorch,
so the training build adds `--requires torch`. In an offline
environment install PyTorch first or supply local wheels for it and
its dependencies with `--find-links`. To embed GPU code in the kernel
extension, add `--cuda` and install the wheel with `1cuda` in its name.
This build tag distinguishes files. An installer cannot select a GPU
build by inspecting the machine's driver.

### Keep wheel settings in Goo.toml

Put the Python-facing name and required distributions in the package
that uses them. These fields are optional. The
[`type_paths` setting](#use-an-installed-library) controls checking
independently of wheel metadata.

```toml
[package]
name = "scores"
version = "0.1.0"

[python]
name = "goo_scores"
requires = ["torch>=2.6"]
```

With this manifest `goo wheel` creates the module `goo_scores`.
Use `import goo_scores` in Python. Ordinary `goo build` outputs still
use the Goo package name.

- Set `[package]` `version` in `Goo.toml` to a numeric release such as
  `0.1.0`. Avoid leading zeros in each component.
- Choose the name with `--name`, then `[python] name`, falling back
  to the Goo package name. The selected name must
  start with an ASCII letter, end with a letter or digit and contain
  only ASCII letters, digits, hyphens and underscores. Hyphens become
  underscores for `import`. Case is preserved. Avoid Python keywords.
- Local Goo dependencies are compiled into the module. Each package's
  `requires` contributes to the final wheel, including transitive
  dependencies. A shared package contributes once. Repeat `--requires`
  to add or tighten requirements for one build. Use a name,
  a quoted minimum like `'torch>=2.6'` or a pin like `'numpy==2.2'`.
  The compiler does not resolve packages or infer distributions from
  imports. Specify required distributions explicitly, including ones
  whose names differ from their imports.
- Declare each distribution once per manifest and once at most on
  the command line. Case and runs of `-`, `_` and `.` do not distinguish
  distributions. Across sources the largest minimum wins. A pin must
  agree with all pins and satisfy every minimum. For example, the
  manifest above accepts `--requires 'torch==2.10'`. A pin of `2.5`
  reports both conflicting sources and leaves the old wheel intact.

See [RFC 0176](../rfcs/0176-python-wheels.md) for archive rules,
[RFC 0179](../rfcs/0179-python-package-metadata.md) for a complete
package and the [installation tests](../tests/wheel_install.py) for
an offline installation with a local dependency.

## Distribute Python and Wasm

Create a library with `goo new packet --lib`. In `packet/src/lib.goo`
put `#[target(wasm)]` above the generated `add` function.

```goo
#[target(wasm)]
pub fn add(a: i32, b: i32) -> i32 { a + b }
```

`goo test packet` uses the local Wasmi engine. For distribution, build
the application wheel once per CPython minor release. The default is 3.14.

```sh
goo wheel packet
```

The file `packet/build/packet-0.1.0-cp314-none-any.whl` contains the
Python bytecode, Wasm binary and signatures. The same file works on
different operating systems, architectures and byte orders with a
matching interpreter and the [Wasmi host](../wasm_host/pyproject.toml).
The wheel pins `goo-wasm-host` to the compiler's host version.

Build that dependency once on each destination platform using Rust and
the Goo checkout. These commands use a CPython 3.14 virtual environment
and run from the repository root.

```sh
python3 -m pip wheel ./wasm_host --wheel-dir target/hosts
python3 -m pip install --no-index --find-links target/hosts packet/build/packet-0.1.0-cp314-none-any.whl
python3 -I -c 'import packet; print(packet.add(20, 22))'
```

The last command prints `42`. You can share the host wheel across Goo
packages on compatible machines. It uses the CPython 3.12 stable ABI.
Only the application wheel changes when the Goo code changes. A reachable
`#[target(native)]` function makes the package [platform-specific](#install-a-compiled-module).

## Compile a Python extension

To migrate an existing Python project one function at a time, compile
a Goo package to an importable native extension. On Linux,
install Clang and the matching CPython 3.12, 3.13 or 3.14 development
files. Use `GOO_PYTHON_CONFIG` to select the installation. The compiler
also looks for a configuration tool next to an absolute `GOO_PYTHON`
path before trying `python3-config`.

```sh
goo check examples/numbers -t extension
goo build examples/numbers -t extension -o examples/numbers/build/goo_numbers.so
cd examples/numbers/build
python3
```

```python
import goo_numbers
assert goo_numbers.gcd(54, 24) == 6
assert goo_numbers.describe(97) == "97 is prime"
```

The example uses `goo_numbers` to avoid shadowing Python's standard
`numbers` module. The default is
`build/<package>.so` with hyphens replaced by underscores. With `-o`
the compiler uses the part of the filename before the first dot.
Use an ASCII identifier. Renaming a compiled module changes the
initialization symbol Python looks for, so rebuild to rename it.

The loading interpreter must match the build's CPython ABI. The
extension uses [multi-phase initialization](https://docs.python.org/3/c-api/extension-modules.html)
and keeps separate imports for each module instance. Loading executes
imports and initializes public constants. It leaves `main` untouched.
Ordinary exports accept [positional and keyword arguments](#call-a-goo-function-by-name).
Functions marked `#[kernel]` can additionally accept [contiguous
PyTorch tensors](kernels.md#call-a-kernel-from-python). Pass `out=`
to reuse a [writable tensor](kernels.md#reuse-a-pytorch-tensor) or
[CPU buffer](kernels.md#reuse-a-cpu-output-buffer) on a forward call.
Use [`#[kernel(grad)]`](kernels.md#differentiate-a-kernel) to generate
the backward pass for a differentiable tensor operation. Include the
[`sum` option](kernels.md#sum-over-the-last-dimension) to return a
result per row. Add `--cuda` when building the extension to support
NVIDIA GPUs.

| Goo argument | Python input |
| --- | --- |
| `i32`, `int` | Built-in `int`, with `i32` wrapping modulo 2³² |
| `float` | Built-in `float` or `int` |
| `bool`, `complex`, `str`, `bytes`, `bytearray` | Matching built-in type |
| `None`, `()` | `None` |
| `[T]`, tuple | Built-in list or tuple with recursively checked contents |
| `dict<str, T>` | Built-in dictionary with exact string keys and recursively checked values |
| `List<T>`, `Dict<K, V>`, `Set<T>` | [Original Python object, including subclasses](#read-live-python-containers) |
| `(A, B) => R` as a direct parameter | A [Python callable](#accept-a-python-callback) taking two positional arguments |
| `PyObject` | Any object, preserving identity |

Results also support dictionaries, sets, frozen sets, ranges and
memory views. A unit result becomes `None`. An extension takes
snapshots of plain Python inputs to Goo collection types. A matching
[shared Goo dictionary](#share-a-goo-dictionary-with-python) keeps its
identity in the same module. Live Python types and `PyObject` also
preserve Python identity and side effects.
Expose a wrapper for any unsupported type. Check the export surface
before building with `goo check -t extension`.

An invalid argument raises `TypeError`. A failed assertion raises
`AssertionError` and division by zero raises `ZeroDivisionError`.
See [runtime exceptions](language.md#capturing-a-runtime-exception) for
local recovery. Other Goo traps raise `RuntimeError`.
Exceptions from Python reach the original Python caller. A callback can
enter the extension again. Each active call has its own GC roots and
temporary Python references. See the [tested extension example](../rfcs/0144-python-extensions.md)
and [training comparison](../tests/byte_lm.py).
