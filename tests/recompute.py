"""Cross-check transformer-layer recomputation against normal PyTorch autograd."""

from contextlib import redirect_stdout
from io import StringIO
import os
from pathlib import Path
import subprocess
import sys
from unittest.mock import patch

import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from transformer_reference import exact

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


def compare(api, kernel, bf16, frozen):
  config = dict(vocab_size=31, context=7, width=16, heads=2, layers=1 if frozen else 3,
    ff_width=37, tie_embeddings=not frozen)

  def fresh():
    torch.manual_seed(174)
    model = api.create_kernel_transformer("cpu", ops, config) if kernel else api.create_transformer(options=config)
    if frozen:
      # Non-reentrant checkpointing must also work if its first
      # input has no history but the layer parameters need gradients.
      model["tokens"].weight.requires_grad_(False)
      model["positions"].weight.requires_grad_(False)
    else:
      model["layers"][0].dropout1.p = 0.25
    api.set_micro_batch_size(model, 2)
    api.set_max_grad_norm(model, 0.1)
    api.set_loss_layout(model, "flat" if bf16 else "sequence")
    return model, torch.optim.AdamW(model.parameters(), lr=0.003)

  baseline, control = fresh()
  model, optimizer = fresh()
  before = api.model_config(model)
  api.set_activation_checkpointing(model, enabled=True)
  assert api.model_config(model) == before == api.model_config(baseline)
  exact(model.state_dict(), baseline.state_dict())
  layers = [model["layer"]] if frozen else model["layers"]
  counts = [0] * len(layers)

  def record(layer, args):
    counts[list(layers).index(layer)] += 1

  for layer in layers:
    layer.register_forward_pre_hook(record)
  for step in range(3):
    if step == 2:
      api.set_activation_checkpointing(model, False)
    ids = torch.randint(31, (5, 8))
    x, y = ids[:, :-1], ids[:, 1:].clone()
    y[2:4] = -100
    state = torch.get_rng_state()
    expected = api.train_adamw(baseline, control, x, y, bf16)
    rng = torch.get_rng_state()
    torch.set_rng_state(state)
    counts[:] = [0] * len(layers)
    actual = api.train_adamw(model, optimizer, x, y, bf16)
    assert counts == [6 if step != 2 else 3] * len(layers), counts
    exact(rng, torch.get_rng_state())
    exact(actual, expected)
    exact(optimizer.state_dict(), control.state_dict())
    exact(model.state_dict(), baseline.state_dict())
    exact(api.last_grad_norm(model), api.last_grad_norm(baseline))
    for name, p in model.named_parameters():
      exact(p.grad, baseline.get_parameter(name).grad)
    assert layers[0].linear1.weight.grad is not None


def modes_and_failure(api):
  model = api.create_model()
  tokens = torch.tensor([[1, 2, 3], [4, 5, 6]])
  labels = tokens + 1
  events = []
  model["layer"].register_forward_pre_hook(lambda layer, args: events.append(torch.is_grad_enabled()))
  api.set_activation_checkpointing(model, True)
  with torch.no_grad():
    expected = api.logits(model, tokens)
  assert events == [False]
  model.eval()
  events.clear()
  evaluation = api.logits(model, tokens)
  evaluation.sum().backward()
  assert events == [True]
  torch.testing.assert_close(evaluation, expected)
  model.train()
  events.clear()
  assert api.generate(model, tokens, max_new_tokens=2).size(1) == 5
  assert model.training and events == [False, False]

  optimizer = torch.optim.AdamW(model.parameters())
  original = {name: p.clone() for name, p in model.state_dict().items()}
  events.clear()
  failure = LookupError("during recomputation")

  def stop(layer, args):
    if len(events) == 2:
      raise failure

  handle = model["layer"].register_forward_pre_hook(stop)
  try:
    api.train_adamw(model, optimizer, tokens, labels)
  except LookupError as error:
    assert error is failure
  else:
    raise AssertionError("backward did not call the layer again")
  handle.remove()
  assert not optimizer.state
  exact(original, dict(model.state_dict()))
  events.clear()
  assert api.train_adamw(model, optimizer, tokens, labels).isfinite()
  assert events == [True, True]
  assert all(slot["step"].item() == 1 for slot in optimizer.state.values())


def retained(api):
  # Count unique backing storages saved for backward, excluding
  # parameters and the tensors supplied by the caller.
  torch.manual_seed(42)
  config = dict(vocab_size=256, context=128, width=128, layers=6)
  model = api.create_transformer(options=config)
  api.set_loss_layout(model, "flat")
  ids = torch.randint(256, (8, 129))
  excluded = {p.untyped_storage().data_ptr() for p in [ids, *model.parameters()]}

  def count(enabled):
    api.set_activation_checkpointing(model, enabled)
    model.zero_grad(set_to_none=True)
    saved = {}

    def remember(tensor):
      storage = tensor.untyped_storage()
      if storage.data_ptr() not in excluded:
        saved[storage.data_ptr()] = storage.nbytes()
      return tensor.detach()

    with torch.autograd.graph.saved_tensors_hooks(remember, lambda value: value):
      loss = api.loss_for(model, ids[:, :-1], ids[:, 1:])
    loss.backward()
    return sum(saved.values()), loss.detach(), [p.grad for p in model.parameters()]

  eager, loss, grads = count(False)
  smaller, other, recomputed = count(True)
  exact(loss, other)
  exact(grads, recomputed)
  assert 0 < smaller < eager
  print(api.__file__, "bytes saved for backward", eager, "to", smaller, flush=True)


for api in apis:
  modes_and_failure(api)
  for kernel in [False, True] if native else [False]:
    for bf16 in (False, True):
      for frozen in (False, True):
        compare(api, kernel, bf16, frozen)
  print(api.__file__, "layer counts, failures, gradients, RNG and AdamW matched", flush=True)
  retained(api)


state = root / "activation.pt"
clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
clean.update(PYTHONPATH=str(root), GOO_DEVICE="cpu", GOO_CONTEXT="8", GOO_LAYERS="3",
  GOO_BATCH_SIZE="5", GOO_MICRO_BATCH_SIZE="3", GOO_STEPS="7", GOO_SAMPLER="shuffle",
  GOO_TIE_EMBEDDINGS="1", GOO_SAVE_STATE=str(state), GOO_LEARNING_RATE="0.002",
  GOO_MAX_GRAD_NORM="0.15", GOO_WARMUP_STEPS="3")


def train(executable=False, **options):
  settings = {**clean, **options}
  if executable and native:
    result = subprocess.run([native], text=True, capture_output=True, env=settings)
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout
  with patch.dict(os.environ, settings, clear=True), redirect_stdout(StringIO()) as output:
    bytecode.main()
  return output.getvalue()


def read():
  return torch.load(state, map_location="cpu", weights_only=True)


def reject(**options):
  original = state.read_bytes()
  try:
    train(**options)
  except (AssertionError, ValueError, TypeError):
    assert original == state.read_bytes()
    return
  raise AssertionError(options)


def restart(kernel):
  config = dict(GOO_MODEL="kernel", GOO_OPTIMIZER="clipped_sgd", GOO_PRECISION="bf16") if kernel else {}
  train(**config)
  normal = read()
  assert "activation_checkpointing" not in normal["settings"]
  config["GOO_ACTIVATION_CHECKPOINTING"] = "1"
  reject(GOO_RESUME=str(state), **config)
  train(**config)
  uninterrupted = read()
  assert uninterrupted["settings"]["activation_checkpointing"] is True
  normal["settings"]["activation_checkpointing"] = True
  exact(normal, uninterrupted)
  train(kernel, GOO_STEPS="3", **config)
  output = train(not kernel, GOO_STEPS="4", GOO_RESUME=str(state), **config)
  assert "resuming training from step 3" in output
  exact(read(), uninterrupted)
  for api in apis:
    model = api.load_checkpoint(str(state))
    exact(model.state_dict(), uninterrupted["model"])
    assert not model.training and not getattr(model, "goo_checkpoint_layer", None)
  config.pop("GOO_ACTIVATION_CHECKPOINTING")
  reject(GOO_RESUME=str(state), **config)
  # Integer 1 compares equal to True in a Python dictionary.
  uninterrupted["settings"]["activation_checkpointing"] = 1
  torch.save(uninterrupted, state)
  reject(GOO_RESUME=str(state), GOO_ACTIVATION_CHECKPOINTING="1", **config)


restart(False)
if native:
  restart(True)
for value in ["", "2", "yes", "-1", "1.0"]:
  reject(GOO_ACTIVATION_CHECKPOINTING=value)
reject(GOO_ACTIVATION_CHECKPOINTING="1", GOO_CUDA_GRAPH="1", GOO_DEVICE="cuda")
print("activation checkpoint settings and cross-host restarts matched", flush=True)
