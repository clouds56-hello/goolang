import type { Artifacts } from "./compiler.ts";

interface SampleSource {
  path: string;
  focus?: string;
  kernel?: string;
  local?: { requires: string; command: string };
}

export interface Example {
  id: string;
  file: string;
  title: string;
  group: string;
  summary: string;
  source: string;
  output: string | null;
  guide: string;
  python?: { code: string; packages?: string };
  focus?: string;
  kernel?: string;
  local?: SampleSource["local"];
  preview?: { hir: Artifacts["hir"]; declaration: number };
}

export function defaultTab(example: Example, compact = false) {
  if (example.local) return "mir";
  if (example.kernel) return "plan";
  if (compact && !example.python) return "output";
  if (example.preview) return "hir";
  if (example.id === "ssa") return "mir";
  return example.python ? "bytecode" : "output";
}

type Definition = [
  id: string, title: string, group: string, summary: string, guide: string, python?: Example["python"], source?: SampleSource,
];

export const examples: Definition[] = [
  ["squares", "Sum of squares", "Collections", "Chain map and sum to square five numbers and add the results.", "language/#uniform-calls"],
  ["call_selection", "Choosing a sum", "Basics", "Compare a cart’s discounted price, the checkout total with delivery and the original sum of its prices. See which function each call selects.", "standard_library/#choosing-a-function"],
  ["hello", "Hello, Goo!", "Basics", "Start with a main function and print a line of text.", "language/#source-and-values"],
  ["ssa", "Branches and loops", "Basics", "Change the limit to sum odd or even numbers. In MIR, follow the first value into the loop and see how the running total changes.", "compiler/#typed-ssa-mir"],
  ["add", "Gradual typing", "Python", "Choose add, add_integers or add_i32 to see how the same + uses Python dispatch, arbitrary precision or wrapping arithmetic.", "python/#accelerate-wrapping-addition",
    { code: 'import add\nprint(add.add("go", "o"))\nprint(add.add_integers(2147483647, 1))\nprint(add.add_i32(2147483647, 1))' }],
  ["torch_layers", "Train a PyTorch layer", "Python", "Define an nn.Module subclass in Goo. Inspect Projection::forward and run an optimizer step with PyTorch autograd.", "python/#define-a-python-subclass", {
    packages: "PyTorch",
    code: `import torch
from torch_layers import Projection

layer = Projection(width=4)
optimizer = torch.optim.SGD(layer.parameters(), lr=0.1)
x = torch.ones(2, 4)
loss = layer(x).square().mean()
loss.backward()
assert layer.gain.grad is not None
optimizer.step()
print(loss.item())`,
  }, { path: "torch_layers/src/layers.goo", focus: "Projection::forward" }],
  ["torch_autograd", "Write a custom backward pass", "Python", "Save the input to a Goo square function. Follow the gradient through Square::backward when PyTorch runs autograd.", "python/#write-a-custom-backward-pass", {
    packages: "PyTorch",
    code: `import torch
from torch_autograd import square

x = torch.tensor(3.0, requires_grad=True)
y = square(x)
y.backward()
assert y.item() == 9.0
assert x.grad.item() == 6.0
print(x.grad.item())`,
  }, { path: "torch_layers/src/autograd.goo", focus: "Square::backward" }],
  ["rms_norm", "RMSNorm with TileLang", "Kernels", "Compare the default CUDA schedule with the B200 and CANN overrides. Watch the thread count and the reduction change.", "tilelang/#override-a-target", {
    packages: "PyTorch and TileLang",
    code: `import torch
from rms_norm import rms_norm

x = torch.randn(2, 37)
w = torch.randn(37)
y = rms_norm(x, w, 1e-5)
expected = torch.nn.functional.rms_norm(x, (37,), w, 1e-5)
torch.testing.assert_close(y, expected)`,
  }, { path: "tile_ops/src/norm.goo", kernel: "rms_norm" }],
  ["mixed_pipeline", "One pipeline, four backends", "Kernels", "Follow a Python host from native tokenization through TileLang softmax to a Wasm classifier. Select tokenize or classify in MIR to see its target.", "targets/#choose-a-backend-for-one-function", undefined, {
    path: "mixed_pipeline/src/main.goo", focus: "predict", kernel: "probabilities",
    local: {
      requires: "Run the package from the repository root on Linux with Clang, CPython development headers, PyTorch and TileLang. Goo builds the companion libraries for its native and Wasm functions.",
      command: "GOO_DEVICE=cpu goo run examples/mixed_pipeline",
    },
  }],
  ["nullable", "Nullable values", "Types", "Check None directly and use ?. to greet a user only when a name is available.", "language/#nullable-values"],
  ["propagation", "Returning a failure", "Types", "Compare two uses of n! + 1. Select advance to see its inferred Result in HIR and RAISE_VARARGS in Python bytecode.", "language/#propagating-a-failure"],
  ["saved_result", "Saving a result", "Types", "Choose delayed in MIR and find the print before branch_result. Switch to Bytecode to see when Python raises the saved failure.", "language/#saving-a-result"],
  ["exceptions", "Catching exceptions", "Types", "Read a setting and distinguish a missing key from an invalid number. Select read in MIR to see both operations share one handler.", "language/#capturing-a-runtime-exception"],
  ["context_outcomes", "Handling a failed batch", "Types", "Commit a batch, skip an empty one and turn a negative size into a message. Inspect step in HIR to see the exit hook.", "language/#handling-a-failure-in-exit"],
  ["transparent", "Transparent enums", "Types", "Pass strings, bytes and None directly to an enum, then match its named variants.", "language/#transparent-enums"],
  ["readings", "Union types", "Types", "Work with numbers and strings in one list, then narrow each value with is.", "language/#unions-and-overloads"],
  ["dispatch", "Multiple dispatch", "Types", "Render a temperature, a status message and a missing reading. Select a signature in HIR to find its implementation, then follow the branches in MIR.", "language/#unions-and-overloads"],
  ["sequence", "Structural interfaces", "Types", "Read the last item of a list or a string through the same Sequence interface.", "language/#interface-protocols"],
  ["collections", "Word counts", "Collections", "Count names with a generic dictionary. Inspect tally in the IR tab to see its inferred key requirement.", "language/#inferred-type-requirements"],
  ["closures", "Functions as values", "Basics", "Capture a value in a closure and pass it to a generic function.", "language/#collections-and-functions-as-values"],
  ["grades", "Matching ranges", "Types", "Match scores against ranges and handle missing and invalid grades.", "language/#named-data-and-matching"],
  ["primitives", "Python primitives", "Basics", "Calculate with large integers, complex numbers and UTF-8 bytes.", "primitives/"],
  ["patterns", "Matching events", "Collections", "Read an event stream with enum patterns and skip missing readings.", "language/#named-data-and-matching"],
  ["numpy_polars", "NumPy and Polars", "Python", "Calculate batch throughput and find the nearest points. Follow a Polars table into NumPy and back.", "python/#use-numpy-and-polars", {
    packages: "NumPy and Polars",
    code: `import numpy as np
import polars as pl
from numpy_polars import rank_by_distance

points = pl.DataFrame({
  "name": ["oak", "ash"],
  "x": [4.0, 3.0],
  "y": [5.0, 1.0],
})
print(rank_by_distance(points, np.array([1.0, 1.0])).rows())`,
  }],
  ["live_batch", "Live Python containers", "Python", "Check one token in a Python dictionary of lists. A bad item becomes None, and a later read sees the repaired value.", "python/#read-live-python-containers", {
    code: `from live_batch import token

batch = {"ids": [7, "pending"]}
assert token(batch, 0) == 7
assert token(batch, 1) is None
batch["ids"][1] = 9
print(token(batch, 1))`,
  }],
  ["shared_dict", "A shared dictionary", "Python", "Let a Python callback update a Goo dict in place. Goo sees both increments through the original reference.", "python/#share-a-goo-dictionary-with-python", {
    code: `from shared_dict import count_steps

def step(state):
  assert isinstance(state, dict)
  state["steps"] += 1

print(count_steps(step))`,
  }],
  ["array_dispatch", "Dispatch on NumPy arrays", "Python", "Accept an array or a list. Multiple dispatch reuses an ndarray and calls asarray only for the fallback.", "python/#dispatch-on-python-objects", {
    packages: "NumPy",
    code: `import numpy as np
from array_dispatch import add

print(add([1, 2], np.array([3, 4])))`,
  }],
  ["tile_matmul", "Tiled matrix multiplication", "Kernels", "Select acc to follow the running sum through a pipelined GEMM. A plain call uses 32 × 64 × 32 tiles. Use matmul::<_> to tune on CUDA.", "tilelang/#choose-tile-sizes", {
    packages: "PyTorch and TileLang",
    code: `import torch
from tile_matmul import matmul

a = torch.randn(32, 64)
b = torch.randn(64, 64)
torch.testing.assert_close(matmul(a, b), a @ b)`,
  }, { path: "transformer_kernels/src/matrix.goo", kernel: "matmul" }],
  ["deepseek", "DeepSeek kernels", "Kernels", "Multiply by a transposed weight matrix without allocating a transpose. Switch kernels to inspect SwiGLU, its gradients and Sinkhorn normalization.", "tilelang/#tile-a-matrix-product", {
    packages: "PyTorch and TileLang",
    code: `import torch
from deepseek import gemm_nt

x = torch.randn(32, 64)
w = torch.randn(32, 64)
torch.testing.assert_close(gemm_nt(x, w), x @ w.T)`,
  }, { path: "transformer_kernels/src/deepseek.goo", kernel: "gemm_nt" }],
  ["flash_attention", "FlashAttention", "Kernels", "Share two key and value heads across four query heads. Follow the grouped reads and see how the output packs all heads for each token.", "tilelang/#share-key-and-value-heads", {
    packages: "PyTorch and TileLang",
    code: `import torch
from flash_attention import flash_fwd

q = torch.randn(1, 4, 65, 64)
k, v = torch.randn(2, 1, 2, 65, 64)
y, _ = flash_fwd(q, k, v, 0.125, True)
assert y.transpose(1, 2).is_contiguous()
ref = torch.nn.functional.scaled_dot_product_attention(
  q, k, v, is_causal=True, enable_gqa=True,
)
torch.testing.assert_close(y, ref, atol=1e-4, rtol=1e-4)`,
  }, { path: "transformer_kernels/src/flash.goo", kernel: "flash_fwd" }],
  ["flash_backward", "FlashAttention backward", "Kernels", "Compute the query gradient and a dot product per row in one launch. Switch to flash_dkv to see how the key and value gradients reuse those dot products.", "tilelang/#train-with-the-attention-kernels", {
    packages: "PyTorch and TileLang",
    code: `import torch
from flash_backward import flash_bwd

q = torch.randn(1, 4, 65, 64, requires_grad=True)
k, v = torch.randn(2, 1, 2, 65, 64, requires_grad=True).unbind()
# Broadcast each KV head across two queries for the reference.
groups = q.unflatten(1, (2, 2))
scores = (groups @ k.unsqueeze(2).transpose(-2, -1)) * 0.125
future = torch.ones(65, 65, dtype=torch.bool).triu(1)
scores = scores.masked_fill(future, -torch.inf)
out = (scores.softmax(-1) @ v.unsqueeze(2)).flatten(1, 2)
grad = torch.randn_like(out)
ref = torch.autograd.grad(out, (q, k, v), grad)
with torch.no_grad():
  lse = scores.logsumexp(-1).flatten(1, 2)
  got = flash_bwd(q, k, v, out, lse, grad, 0.125, True)
torch.testing.assert_close(got, ref, atol=1e-4, rtol=1e-4)`,
  }, { path: "transformer_kernels/src/flash_backward.goo", kernel: "flash_dq" }],
  ["llama_step", "Llama training step", "Kernels", "Train a rotary decoder with Goo FlashAttention and SwiGLU. Inspect the calls into PyTorch that compute the loss, run backward and update the weights.", "rotary_lm/#train-with-goo-kernels", {
    packages: "PyTorch, TileLang and the rotary_lm and transformer_kernels modules from the guide",
    code: `import runpy
runpy.run_path("llama_step.pyc", run_name="__main__")`,
  }, { path: "llama_step.goo", focus: "train_step" }],
  ["tensors", "PyTorch models", "Python", "Describe a model with a forward method and return the original tensor.", "python/#call-a-model-through-an-interface",
    { packages: "PyTorch", code: "import tensors, torch\nx = torch.tensor([1.0])\nassert tensors.run(torch.nn.Identity(), x) is x" }],
  ["records", "Binary records", "Collections", "Split UTF-8 labels from a binary payload and handle an absent separator.", "language/#ranges-slices-and-buffers"],
  ["context", "Context managers", "Python", "Write to a Python text stream and let with close it on return.", "python/#use-a-python-context-manager",
    { code: 'import context\nprint(context.greeting("Goo"))' }],
  ["badges", "Mutable byte arrays", "Collections", "Turn a byte literal into a bytearray and replace a slice with a formatted badge number.", "language/#ranges-slices-and-buffers"],
  ["trace_training", "Tracing a training step", "Types", "Watch a batch enter and exit a with block, even when an empty batch skips the update.", "macros/"],
];
