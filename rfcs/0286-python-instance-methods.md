# RFC 0286 · Use a Goo export as a Python instance method

**Status** Implemented
**Opened** 2026-12-21
**Related work** [Receiver methods](0057-receiver-methods.md), [Python names](0183-python-keyword-arguments.md), [Defaults](0184-python-default-arguments.md), [Errors](0187-python-result-errors.md), [Inherited calls](0260-python-inherited-methods.md), [Unannotated parameters](0284-unannotated-python-functions.md)

## Problem

A project wants to move the body of `forward` to Goo and keep its
Python subclass, constructors, hooks and callers. Assigning a compiled
function to the class works in bytecode. The same assignment from a
native extension leaves out the instance. A call to `model.forward(x)`
then fails with a missing argument, or binds `x` to the wrong parameter
when the remaining parameters have defaults.

## Guide

Save this as `ops.goo`.

```rust
#[python(method)]
pub fn forward(self, x) {
  self.transform(x) + self.bias
}
```

Build it with `goo build ops.goo -t python --out-dir out` or
`goo build ops.goo -t extension --out-dir out`. Use the same Python
version as the build and put `out` on `PYTHONPATH`. Python still owns
the class and its inheritance.

```python
import ops


class Base:
  def __init__(self, bias):
    self.bias = bias

  def transform(self, x):
    return 2 * x


class Layer(Base):
  forward = ops.forward


class Scaled(Layer):
  def transform(self, x):
    return 3 * x

  def forward(self, x):
    return super().forward(x) * 10


layer = Layer(1)
assert layer.forward(x=4) == 9
assert Layer.forward(layer, 4) == 9
assert ops.forward(layer, 4) == 9
assert Scaled(1).forward(4) == 130
```

All four calls succeed. `ops.forward(4)` fails with `TypeError` because
a module call needs the instance too. Assign the function on the class
to get binding. Assigning it directly to an instance leaves it unbound.

## Rules

- Reserve the exact attribute `#[python(method)]` on an ordinary
  package-level `pub fn` with a Goo body, no type parameters and at
  least one required input. A function such as `pub fn ready() -> bool`
  cannot receive an instance. Give it a first parameter or drop the
  attribute. Reject duplicate attributes.
- In that position allow bare `self` as the first parameter. It has the
  same dynamic type and result inference as any other unannotated
  parameter. Any ordinary first parameter also works, including
  `model: Module`. Written types retain their usual checks and
  conversions. Use a live Python type when identity matters.
- When the exported object is stored on a Python class, lookup on an
  instance supplies the instance once, before the caller's arguments.
  Access through the class or module takes the full argument list.
  Python chooses the method by its normal lookup rules, including
  overrides and `super()`. The body can call Python methods on its
  receiver. No Goo class, base list or implicit `super` is introduced.
- Keep Python names, positional arguments, keyword checking and errors.
  Combine with `#[python(defaults)]` in either order. An outer `Result`
  follows the [Python error rules](0187-python-result-errors.md).
  A default may refer to the receiver. A stored bound method
  retains its instance as usual. The module does not retain instances
  on account of binding.
- Goo calls, including calls from dependencies, supply the full argument
  list through ordinary lexical lookup. Keep Goo `impl` receiver rules.
  Portable signatures and bodies still work on native and WebAssembly
  targets. A live Python receiver requires a Python host.

## Alternatives and costs

A Python method can call `ops.forward(self, x)` explicitly. This is
useful for custom argument handling. It duplicates the signature in the
common case. `functools.partialmethod(ops.forward)` also works for
calling, but a probe on CPython 3.14 lost the name `forward` on the
bound object. Binding each instance separately adds constructor work.

Bytecode already exports an ordinary Python function. The extension can
use [CPython's instance method API](https://docs.python.org/3/c-api/method.html#c.PyInstanceMethod_New)
once per marked export at import. A native descriptor differs from a
Python function in its runtime type and identity. The class returns
the underlying callable. The standalone descriptor cannot be pickled.
Keep an ordinary module function for callers that serialize the function
itself, such as a worker pool. Wrapping all exports would also change
the behavior of existing class attributes that expect no receiver.

## Compatibility

The new spelling reserves one additional unqualified attribute.
Qualify a custom `python` macro with its module if it uses that exact
invocation. Existing ordinary exports, `impl` methods and callbacks
keep their behavior. No new wheel format or Python helper file is needed.

## Verification

Run the guide on both targets with CPython 3.12–3.14. Check names,
signatures, invalid calls, retained receivers, reentry, collection,
exceptions, defaults and ordinary exports. Test a Python `nn.Module`
with a registered layer, hooks, gradients and a subclass that calls
`super()`. Check Goo calls, portability and rejected declarations.

## Open questions

[RFC 0318](0318-python-classes.md) adds Python class construction
and instance methods declared together in Goo. Class methods and
multiple inheritance in Goo remain open.

## Decision and evidence

The original native extension missed the receiver while the bytecode
function bound it. An explicit attribute preserves standalone function
pickling and class attributes that expect no receiver. The
[extension](../src/native/extension.c) wraps the marked built-in once.
The built-in keeps its own module so imports still resolve during
reentrant calls. Bytecode needs no additional wrapper.

The [tests](../tests/cli/python_methods.rs) run the guide, compare
portable output, and check rejected declarations. The
[Python client](../tests/fixtures/python_methods.py) covers inherited
calls, error identity, named arguments, object lifetime and separate
imports on CPython 3.12–3.14. On both targets a
[PyTorch subclass](../tests/fixtures/torch_methods.py) kept hooks,
called `super().forward` and matched input and parameter gradients
with Python, including after replacing a child layer.
