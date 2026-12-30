# Train a Goo layer in PyTorch

[Projection](src/layers.goo) is a `torch.nn.Module` written in Goo.
It maps a batch of vectors to vectors of the same width. Its linear
projection and per-feature gain are trainable. A registered offset
moves with the model and appears in its state dictionary.

## Run a training step in Goo

Use a Python environment with PyTorch and the CPython version targeted
by Goo. From the repository root, run the [training step](src/main.goo).

```sh
goo run examples/torch_layers
```

The program constructs `Projection` and computes its loss with a
[custom square function](src/autograd.goo). PyTorch calls the Goo
backward pass and updates the weights with SGD. The program measures
the loss again with gradient recording off.
On CPU with the example seed, one run printed `Loss 0.469766 -> 0.401243`.
The numbers can vary with the PyTorch build.

## Use the same layer from Python

Build the package and its type stub. Importing the module defines
the layer without running the training step.

```sh
goo build examples/torch_layers --out-dir build/layers
goo build examples/torch_layers -t pyi --out-dir build/layers
```

Run the following from `build/layers` or put that directory on
`PYTHONPATH`.

```python
import torch
from torch_layers import Projection, apply, square

model = Projection(width=4)
optimizer = torch.optim.SGD(model.parameters(), lr=0.1)
x = torch.randn(8, 4)
optimizer.zero_grad()
loss = square(model(x)).mean()
loss.backward()
assert model.proj.weight.grad is not None
assert model.gain.grad is not None
optimizer.step()
torch.testing.assert_close(apply(model, x), model(x))
```

To use the native extension, build into a separate directory with
`goo build examples/torch_layers -t extension --out-dir build/native_layers`
and run the same Python code there. For installation in another
project, `goo wheel examples/torch_layers` records `torch` as a dependency.
Add `-t extension` to build a wheel for the local native platform.

## Define the gradient in Goo

[`Square`](src/autograd.goo) subclasses `torch.autograd.Function`.
`square(x)` calls `Square.apply(x)`. PyTorch creates the context and
passes it to the two static methods. The forward pass saves `x`.
The backward pass returns `grad * x * 2.0`. This illustrates how to
supply a derivative for a function that PyTorch cannot trace internally,
such as [tiled attention](../transformer_kernels/src/autograd.goo).
For ordinary squaring, PyTorch’s `x.square()` already provides a derivative.

See [the step-by-step example](../../docs/python.md#write-a-custom-backward-pass)
and [RFC 0320](../../rfcs/0320-python-static-methods.md). The tests cover
the gradient, rejection of a second derivative and detection of an input
modified after the forward pass.

## How the layer works

- `#[protocol(init)]` installs `init` as Python’s `__init__`.
  Call `super().__init__()` before assigning modules or parameters.
  The assignments go through PyTorch’s own registration logic.
- `$nn::Module` on the assignment to `proj` checks the child and
  gives the field a type that also accepts `nn.Identity`. Without
  that annotation, reading the installed PyTorch sources through
  [`type_paths`](../../docs/python.md#use-an-installed-library) can
  infer the narrower `nn.Linear` contract.
- `apply` calls `layer(x)` in Goo. This invokes Python’s call protocol,
  including any hooks registered on the layer. Calling `layer.forward(x)`
  directly skips those hooks.
- PyTorch records the tensor operations for autograd. You can put this
  layer into `nn.Sequential`, replace `proj`, or override `forward` from
  Python. Use `model.to("cuda")` and move `x` to the same device to train
  on a supported GPU.

The [training test](../../tests/fixtures/torch_layers.py) compares
outputs, gradients and an SGD update with the equivalent PyTorch
calculation. It also restores the state into a Python subclass.
Run it on both hosts with a local PyTorch installation.

```sh
cargo test --test cli python_subclasses::torch_layers_and_guide -- --ignored
```

Set `GOO_TORCH_DEVICE=cuda` to exercise the GPU in that test.
See [RFC 0318](../../rfcs/0318-python-classes.md) for the class rules.

## Call a TileLang kernel from `forward`

For inference, the same class syntax works with the existing
[RMSNorm kernel](../tile_ops/src/norm.goo). In a copy of the
[`tile_ops` package](../tile_ops), save this as `src/layers.goo`.

```rust
use python::torch;
use python::torch::{Tensor, nn};
use norm::rms_norm;

#[python(class)]
pub type GooNorm: nn::Module {
  #[protocol(init)]
  fn init(self, width: int) {
    super().__init__();
    self.weight = nn::Parameter(torch::ones(width))$Tensor;
  }

  fn forward(self, x: Tensor) -> Tensor {
    rms_norm(x, self.weight, 0.00001)
  }
}

pub fn apply(layer: GooNorm, x: Tensor) -> Tensor { layer(x) }
```

[Build the package with TileLang](../../docs/tilelang.md) and use
`tile_ops.GooNorm(37)` from Python. Move the layer and input to the
same device. Run this example inside `torch.no_grad()`. The kernel
supplies a forward operation only. Use the projection above to
train with PyTorch autograd.
