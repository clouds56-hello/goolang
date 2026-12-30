# RFC 0318 · Define a Python subclass in Goo

**Status** Implemented
**Opened** 2026-12-30
**Related work** [Python class types](0256-python-class-types.md), [named views](0266-named-python-views.md), [instance methods](0286-python-instance-methods.md)

## Problem

A machine learning project wants to import a trainable Goo layer into an
existing PyTorch model. Today a factory can attach a callback to a single
instance. A project can also keep a Python class and move methods to Goo.
The missing operation is to define the class itself, including its identity,
constructor, methods and public name, in the Goo package.

## Guide

Save this as `layers.goo`.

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

The base constructor runs before assignment. PyTorch observes the
assignment and registers the child. Calling `layer(x)` goes through
the inherited call protocol and runs module hooks. Calling
`layer.forward(x)` directly bypasses that protocol.

## Rules

- A `#[python(class)] type` declares a Python class with one imported
  Python class as its base. A `#[pyi] type` continues to describe
  an existing object. Ordinary Goo structs and enums keep their current
  dispatch. The class body contains non-generic methods. Put `self`
  first for an instance method. Receiverless methods are static under
  [RFC 0320](0320-python-static-methods.md). Methods always
  participate in Python lookup. Their names stay out of the enclosing
  module. Use ordinary names for methods and a protocol attribute for
  the initializer. Overloads, explicit dunder methods, `using`
  parameters and multiple bases are outside this change.
- `#[protocol(init)]` binds the method as `__init__`. It returns `()`.
  Without an initializer, Python inherits construction from the base.
  Check available inherited constructor signatures. A constructor
  call produces an instance of the declared class. An inherited
  Python `typing.Self` also refers to that class.
  `super()` in an instance method uses the declaring class and its receiver, even
  when a further Python subclass inherits the implementation.
- Resolve class names at package scope regardless of declaration order.
  Create one class per declaration when the Python host initializes
  the package. Publish public classes as ordinary module attributes.
  A local binding can shadow a constructor. Private namesakes in
  different modules have distinct runtime identities.
  Python owns instance storage, descriptor binding and method lookup.
  Goo accesses live attributes on each read. Preserve positional and
  keyword arguments, defaults and Python exception behavior.
- Infer fields from single direct assignments to `self.name` at the
  top level of the initializer. Keep unknown values, `None`
  placeholders and fields with competing writes dynamic. Reads of
  known fields check the current Python value. Preserve live mutable
  attributes on read. Inference can refine a dynamic field once a
  method’s success type becomes known.
- A dynamic field can be replaced with a different type of child.
  For a known field, choose the contract the replacement should share.
  For example, `nn::Linear(width, width)$nn::Module` permits any
  `nn.Module` when a Python type source would infer `nn.Linear`.
- Preserve the signatures of declared methods for Goo calls and
  generated stubs. The Python boundary exposes a `Result` method’s
  success type and translates an error as for a free Python export.
  A Python override is checked when Goo consumes its result.
- Accept a subclass as its imported base. Use Python instance and
  subclass checks to select [overloads](0307-multiple-dispatch.md)
  through a dynamic input. An existing `#[pyi]` view still requires
  static evidence for dispatch.
- A call on the instance uses the inherited Python call protocol.
  A method named `forward` has no built-in meaning in Goo. PyTorch
  calls it at the appropriate point in its own module protocol.
- Use the same class for constructors, instance checks and method
  boundaries. Bytecode and native extensions share these semantics.
  A native executable can use its embedded Python interpreter.
  A live Python class requires a Python host. Standalone Wasm cannot
  construct one. A method can call functions placed on other targets.

## Alternatives and costs

Creating a new type inside a factory gives each call a different
identity. A Python process loading a saved object also needs to find
its class by importing the module. Setting a name on an instance
cannot provide that guarantee. Using the existing method boundary
adds an interop call per method. Tensor operations stay in PyTorch.

## Verification

Compile the guide and exercise both Python hosts. Check constructors,
repeated instances, subclasses, method overrides, type errors, ordinary
and inherited calls, state restoration, hooks, device and dtype changes,
and an optimizer step. Reject invalid bases, receivers and initializers.

## Open questions

Should methods bound to the class via `cls`, properties or multiple
inheritance be supported later?

## Decision and evidence

The maintainer selected the attribute form for a custom `nn.Module`
before starting a language-level autograd design. A prototype using
`type` and existing Goo method descriptors supported training. It needed
explicit registration to preserve class identity across imports.

The [compiler and host tests](../tests/cli/python_subclasses.rs)
cover declarations, aliases, private namesakes, type checks,
inherited signatures, ordering and dynamic dispatch. The
[Python client](../tests/fixtures/python_subclasses.py) checks
descriptor binding, late overrides, cooperative initialization,
keyword defaults, exception identity, threads and pickling.

The [sample package](../examples/torch_layers/README.md) registered
a child layer, a parameter and a buffer on both Python hosts.
The [PyTorch comparison](../tests/fixtures/torch_layers.py) matched
the reference outputs, input and parameter gradients and SGD updates
on CPU and an RTX 3080 Ti. It also exercised hooks, training mode,
state restoration, child replacement and subclassing. PyTorch records
the tensor graph. [RFC 0320](0320-python-static-methods.md) extends these
rules to the static methods needed for a custom autograd function.
