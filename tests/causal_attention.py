"""Check causal attention against independent scaled and masked implementations."""

from contextlib import redirect_stdout
from io import StringIO
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from unittest.mock import patch

import torch
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from transformer_reference import causal_scores, exact, predict, reference

torch.set_num_threads(1)
root = Path(sys.argv[1]).resolve().parent
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
bytecode = load("byte_lm", sys.argv[1])
apis = [bytecode]
if native:
  sys.path.insert(0, str(root))
  ops = load("train_ops", root / "train_ops.so")
  sys.modules["train_ops"] = ops
  apis.append(load("byte_lm", root / "ext/byte_lm.so"))


def compare(api, kernel, bf16, stacked):
  config = dict(vocab_size=47, context=11, width=24, heads=3 if stacked else 4,
    layers=3 if stacked else 1, ff_width=41, tie_embeddings=stacked)
  torch.manual_seed(174)
  model = api.create_kernel_transformer("cpu", ops, config) if kernel else api.create_transformer(options=config)
  before = api.model_config(model)
  seed = torch.get_rng_state()
  api.set_attention(model, mode="sdpa")
  exact(torch.get_rng_state(), seed)
  assert api.model_config(model) == before
  torch.manual_seed(174)
  control = reference(**config, kernel=kernel)
  exact(model.state_dict(), control.state_dict())
  ids = torch.randint(47, (5, 12))
  inputs = ids[:, :-1]
  expected = predict(control, inputs, kernel)
  actual = api.logits(model, inputs)
  torch.testing.assert_close(actual, expected, rtol=2e-5, atol=2e-6)
  actual.square().mean().backward()
  expected.square().mean().backward()
  for key, p in model.named_parameters():
    torch.testing.assert_close(p.grad, control.get_parameter(key).grad, rtol=2e-5, atol=2e-6)

  # Change every future token. The logits at the earlier positions
  # must depend only on their prefix, including in evaluation mode.
  changed = inputs.clone()
  changed[:, 4:] = (inputs[:, 4:] + 1) % 47
  model.eval()
  with torch.no_grad(), patch.object(torch, "ones", side_effect=AssertionError("allocated mask")):
    first = api.logits(model, inputs)
    second = api.logits(model, changed)
    exact(first[:, :4], second[:, :4])
    assert not torch.equal(first[:, 4:], second[:, 4:])
    exact(api.logits(model, inputs[:, :1]), causal_scores(control, inputs[:, :1], kernel))
  model.train()
  if stacked:
    api.set_activation_checkpointing(model, True)
    api.set_micro_batch_size(model, 2)
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  other = torch.optim.AdamW(control.parameters(), lr=0.003)
  for _ in range(3):
    ids = torch.randint(47, (5, 12))
    inputs, labels = ids[:, :-1], ids[:, 1:].clone()
    labels[2:4] = -100
    other.zero_grad(set_to_none=True)
    total = labels.ne(-100).sum()
    losses = []
    step = 2 if stacked else 5
    for start in range(0, 5, step):
      chunk = slice(start, start + step)
      with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
        logits = causal_scores(control, inputs[chunk], kernel)
        loss = functional.cross_entropy(logits.transpose(1, 2), labels[chunk],
          reduction="sum" if stacked else "mean")
        if stacked:
          loss = loss / total
      losses.append(loss.detach())
      loss.backward()
    other.step()
    actual = api.train_adamw(model, optimizer, inputs, labels, bf16)
    exact(actual, sum(losses))
    for key, p in model.named_parameters():
      exact(p.grad, control.get_parameter(key).grad)
    exact(model.state_dict(), control.state_dict())
    exact(optimizer.state_dict(), other.state_dict())


def validate(api):
  model = api.create_model()
  ids = torch.tensor([[1, 2, 3]])
  original = api.logits(model, ids)
  for bad in ["", "automatic", "SDPA", "unmasked", None]:
    try:
      api.set_attention(model, bad)
    except (TypeError, ValueError):
      pass
    else:
      raise AssertionError(f"accepted attention {bad!r}")
    exact(original, api.logits(model, ids))
  api.set_attention(model, "sdpa")
  api.set_attention(model, "masked")
  exact(original, api.logits(model, ids))


def custom_kernel(api):
  class Kernel(torch.nn.Module):
    def __init__(self):
      super().__init__()
      self.register_buffer("counter", torch.tensor(0))

    def forward(self, q, k, v, causal):
      assert causal is True and q.shape == k.shape == v.shape
      assert q.stride(-1) == 1 and not q.is_contiguous()
      self.counter.add_(1)
      return functional.scaled_dot_product_attention(q, k, v, is_causal=True)

  model = api.create_transformer(options=dict(layers=2, context=5))
  ids = torch.randint(256, (2, 5))
  api.set_attention(model, "sdpa")
  expected = api.logits(model, ids).detach()
  keys = tuple(model.state_dict())
  kernel = Kernel()
  api.set_attention(model, "sdpa", kernel=kernel)
  assert tuple(model.state_dict()) == keys
  with tempfile.TemporaryDirectory(dir=root) as folder:
    path = str(Path(folder) / "model")
    api.save_model(model, path)
    restored = api.load_model(path)
    assert restored.goo_attention == "sdpa"
    assert getattr(restored, "goo_attention_kernel", None) is None
    exact(api.logits(restored, ids).detach(), expected)
  for mode, bad in [("masked", kernel), ("sdpa", 3)]:
    try:
      api.set_attention(model, mode, bad)
    except ValueError as error:
      assert "kernel" in str(error)
    else:
      raise AssertionError("accepted invalid custom attention")

  api.set_activation_checkpointing(model, True)
  actual = api.logits(model, ids)
  exact(actual.detach(), expected)
  assert kernel.counter.item() == 2
  # A delayed backward still needs the same function used in forward.
  api.set_attention(model, "sdpa")
  actual.square().sum().backward()
  assert kernel.counter.item() == 4
  exact(api.logits(model, ids).detach(), expected)
  assert kernel.counter.item() == 4


def interrupted_backward(api):
  model = api.create_transformer(options=dict(layers=2, context=5))
  api.set_attention(model, "sdpa")
  api.set_activation_checkpointing(model, True)
  optimizer = torch.optim.AdamW(model.parameters())
  ids = torch.randint(256, (3, 6))
  weights = {key: p.clone() for key, p in model.state_dict().items()}
  original = functional.scaled_dot_product_attention
  failure = LookupError("attention recomputation")
  calls = []

  def record(q, k, v, **options):
    assert options == {"is_causal": True}
    calls.append(q.size(2))
    if len(calls) == 3:
      raise failure
    return original(q, k, v, **options)

  def step():
    return api.train_adamw(model, optimizer, ids[:, :-1], ids[:, 1:])

  with patch.object(functional, "scaled_dot_product_attention", record):
    try:
      step()
    except LookupError as error:
      assert error is failure
    else:
      raise AssertionError("expected the recomputation failure")
  assert calls == [5, 5, 5] and not optimizer.state
  exact(dict(model.state_dict()), weights)
  assert step().isfinite()


def retained(api, length):
  torch.manual_seed(42)
  model = api.create_transformer(options=dict(context=length, width=64, layers=4))
  api.set_loss_layout(model, "flat")
  ids = torch.randint(256, (2, length + 1))
  exclude = {p.untyped_storage().data_ptr() for p in [ids, *model.parameters()]}

  def count(mode):
    saved = {}

    def remember(value):
      storage = value.untyped_storage()
      if storage.data_ptr() not in exclude:
        saved[storage.data_ptr()] = storage.nbytes()
      return value.detach()

    api.set_attention(model, mode)
    model.zero_grad(set_to_none=True)
    with torch.autograd.graph.saved_tensors_hooks(remember, lambda value: value):
      loss = api.loss_for(model, ids[:, :-1], ids[:, 1:])
    loss.backward()
    return sum(saved.values()), loss.detach()

  full, loss = count("masked")
  flagged, actual = count("sdpa")
  torch.testing.assert_close(actual, loss)
  print(api.__file__, length, "retained bytes for masked and sdpa", full, flagged, flush=True)


for api in apis:
  validate(api)
  custom_kernel(api)
  interrupted_backward(api)
  for kernel in [False, True] if native else [False]:
    for bf16 in (False, True):
      for stacked in (False, True):
        compare(api, kernel, bf16, stacked)
  print(api.__file__, "causality, gradients, AdamW, precision and checkpointing passed", flush=True)
  for length in (128, 512, 2048):
    retained(api, length)


def reject(call, *args):
  try:
    with redirect_stdout(StringIO()):
      call(*args)
  except (AssertionError, ValueError, TypeError, RuntimeError):
    return
  raise AssertionError(f"accepted invalid setting or data {args}")


def files(folder, kernel):
  state, model_path, bad, records, adapter, merged = [
    folder / name for name in ("state.pt", "model.pt", "bad.pt", "rows.jsonl", "tune.pt", "merged.pt")
  ]
  clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
  clean.update(PYTHONPATH=str(root), GOO_DEVICE="cpu")
  config = dict(GOO_CONTEXT="13", GOO_BATCH_SIZE="5", GOO_MICRO_BATCH_SIZE="3",
    GOO_SAMPLER="shuffle", GOO_ACTIVATION_CHECKPOINTING="1", GOO_LAYERS="2",
    GOO_TIE_EMBEDDINGS="1", GOO_ATTENTION="sdpa", GOO_SAVE_STATE=str(state), GOO_STEPS="5")
  if kernel:
    config.update(GOO_MODEL="kernel", GOO_OPTIMIZER="clipped_sgd", GOO_PRECISION="bf16")

  def train(executable=False, **options):
    env = {**clean, **config, **options}
    if executable and native:
      result = subprocess.run([native], capture_output=True, text=True, env=env)
      assert result.returncode == 0, result.stdout + result.stderr
      return result.stdout
    with patch.dict(os.environ, env, clear=True), redirect_stdout(StringIO()) as output:
      bytecode.main()
    return output.getvalue()

  def run(executable, *args, **options):
    program = [native] if executable and native else [sys.executable, sys.argv[1]]
    result = subprocess.run([*program, *args], capture_output=True, text=True,
      env={**clean, "GOO_ATTENTION": "masked", **options})
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout

  def read(path):
    return torch.load(path, weights_only=True, map_location="cpu")

  train()
  full = read(state)
  assert full["settings"]["attention"] == "sdpa"
  train(kernel, GOO_STEPS="2")
  output = train(not kernel, GOO_RESUME=str(state), GOO_STEPS="3")
  assert "resuming training from step 2" in output
  exact(full, read(state))
  before = state.read_bytes()
  for value in ("masked", "", "unmasked"):
    reject(lambda: train(GOO_ATTENTION=value, GOO_RESUME=str(state)))
    assert state.read_bytes() == before

  run(kernel, "export_model", state, model_path)
  standalone = read(model_path)
  assert standalone["attention"] == "sdpa"
  ids = torch.tensor([[1, 4, 5]])
  for api in apis:
    loaded = api.load_checkpoint(str(state))
    exported = api.load_model(str(model_path))
    assert loaded.goo_attention == exported.goo_attention == "sdpa"
    exact(loaded.state_dict(), exported.state_dict())
    with torch.no_grad():
      exact(api.logits(loaded, ids), api.logits(exported, ids))
    exact(api.generate(loaded, ids, 5), api.generate(exported, ids, 5))
    for value in ("masked", "SDPA", "causal", None, 1, True, ["sdpa"]):
      torch.save({**standalone, "attention": value}, bad)
      reject(api.load_model, str(bad))
      torch.save({**full, "settings": {**full["settings"], "attention": value}}, bad)
      reject(api.load_checkpoint, str(bad))

  records.write_text('{"prompt":"x=","completion":"x"}\n{"prompt":"y=","completion":"y"}\n')
  options = dict(GOO_LORA_RANK="3", GOO_EPOCHS="2", GOO_BATCH_SIZE="2",
    GOO_ACTIVATION_CHECKPOINTING="1")
  run(False, "fine_tune", model_path, records, merged, **options)
  expected = read(merged)
  assert expected["attention"] == "sdpa"
  assert any(not torch.equal(t, standalone["weights"][key]) for key, t in expected["weights"].items())
  run(True, "fine_tune", model_path, records, adapter, **options, GOO_LORA_OUTPUT="adapter")
  for api in apis:
    restored = api.load_adapted_model(str(model_path), str(adapter))
    assert restored.goo_attention == "sdpa"
    exact(dict(restored.state_dict()), expected["weights"])
  run(True, "merge_adapter", model_path, adapter, merged)
  exact(read(merged), expected)
  print("kernel" if kernel else "standard", "restart, export, generation and adapters matched", flush=True)


with tempfile.TemporaryDirectory(dir=root) as tmp:
  files(Path(tmp), False)
  if native:
    files(Path(tmp), True)
