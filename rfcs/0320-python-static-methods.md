# RFC 0320 · Static methods and decorators on Python subclasses

**Status** Implemented
**Opened** 2026-12-30
**Related work** [Python subclasses](0318-python-classes.md), [instance methods](0286-python-instance-methods.md)

## Problem

A custom PyTorch autograd function receives a context as its first argument.
Python must pass that context unchanged. The framework also provides a
decorator, `once_differentiable`, to constrain a handwritten backward pass
to first derivatives. Requiring a separate Python class to connect two
Goo kernels makes it harder to distribute a self-contained module.

## Guide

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

For a scalar input of 3 with gradient tracking enabled, `square` returns
9 and `backward()` gives the input a gradient of 6. Call the inherited
`apply` entry point to let PyTorch create the node and supply `ctx`.

Writing `#[protocol(init)] fn init(width: int) {}` is an error. Write
`fn init(self, width: int)` under the same attribute.

## Rules

- In a `#[python(class)]` body, a method starting with bare `self` is an
  instance method. A method without a receiver is static, including a method
  with zero inputs. Initializers require a receiver. Only instance methods
  have an implicit receiver for `super()`.
- A direct `Class.method(args)` or `Class::method(args)` call checks the
  static method's full parameter list, as does `instance.method(args)`.
  A local binding can shadow the class object in a dot call. A method
  taken as a value is a Python callable. Calls read the current Python
  attribute before evaluating arguments and check the result as they
  do for instance methods. An inherited entry point with no signature
  available, such as `Square.apply`, stays dynamic.
- A method attribute such as `#[once_differentiable]` must resolve to a
  Python import in the declaring file. The decorator accepts the method
  callable and returns a callable with the same signature. Goo trusts that
  promise. Apply stacked decorators from the closest attribute outwards
  once at class creation. Wrap static methods in `staticmethod` last.
  The initializer attribute `#[protocol(init)]` keeps its existing
  meaning. Reject arguments on imported decorators and reject direct
  uses of the built-in `staticmethod`, `classmethod` and `property`
  descriptors as decorators. Other declaration attributes outside
  Python class bodies keep their existing rules.
- Class creation, descriptors, inherited entry points, graph construction
  and exceptions use the Python runtime. Module initialization propagates
  decorator failures. Generated stubs include `@staticmethod` and keep
  the full parameter list. When reading type sources, recognize a
  single `@staticmethod` decorator and retain every parameter. Other
  decorators in a Python source file can change a signature and keep
  their existing inference rules.
- CPython bytecode and native Python hosts have the same binding rules.
  Standalone Wasm cannot host Python classes.

## Alternatives and costs

Recognizing PyTorch names in the compiler couples method binding to a
particular library. Explicit `#[staticmethod]` repeats the distinction
already expressed by the presence of `self` in Goo. Arbitrary Python
decorators can change a signature. The supported contract restricts them
to callable wrappers that preserve it.

## Compatibility

Receiverless methods in Python classes were previously rejected. Existing
instance methods and top-level `#[python(method)]` exports keep their
binding rules. In the serialized IR, each entry of `python_classes`
now describes the linked function, its static binding flag and any
imported decorators. Tools reading method indices from the previous
format should read the entry's `function` field.

## Verification

Check signatures, default arguments, lookup on classes and instances,
decorator order and errors in both Python hosts. Compare a first-order
FlashAttention node with PyTorch including saved tensors, non-contiguous
gradients, checkpointing and a training step.

## Open questions

Decorator factories, class methods taking `cls` and higher derivatives
are separate follow-ups.

## Decision and evidence

The design uses Python class creation and imported decorators. The
[training example](../examples/torch_layers/src/main.goo) uses `square`
in its loss, and the [Goo attention class](../examples/transformer_kernels/src/autograd.goo)
pairs the TileLang kernels. Neither operation requires a compiler rule
for PyTorch. The sample's derivative is handwritten.

- [Compiler and Python host tests](../tests/cli/python_subclasses.rs)
  cover static and instance calls, defaults, aliases, inferred results,
  invalid declarations and consuming a generated stub in another package.
  The [Python client](../tests/fixtures/python_static.py) checks decorator
  order, initialization errors and lookup after a Python replacement.
- [PyTorch tests](../tests/fixtures/torch_layers.py) check the first
  derivative, a rejected second derivative and detection of a saved
  tensor modified in place.
- [Attention tests](../tests/fixtures/check_transformer_kernels.py)
  compare saved storage, output gradients, parameter updates and
  optimizer state. The tests replay both layers on the checkpointed
  update. Both Python bytecode and native extensions passed on CPU and
  an RTX 3080 Ti.
