"""Check low-rank factors, AdamW state, validation and standalone export on CPU."""

from contextlib import ExitStack
from copy import deepcopy
import json
import math
from pathlib import Path
import sys
import tempfile
from unittest.mock import patch

import torch
from torch import nn
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from fine_tune import api, batch, native, pairs, read, root, run, settings, vocab
from transformer_reference import exact, predict, reference


def project(module, down, up, scale):
  # Use a replacement for forward in the reference. The Goo trainer
  # calls the original linear layer and adds a result in a hook.
  def call(x):
    base = functional.linear(x, module.weight, module.bias)
    return base + functional.linear(functional.linear(x, down), up) * scale
  return call


def layers(model):
  return model["layers"] if "layers" in model else [model["layer"]]


def gradients(params):
  return [p.grad.detach().clone() for p in params]


def tensors(params):
  return [p.detach().clone() for p in params]


def independent(initial, config, kernel, bf16, rank, alpha):
  model = reference(**config, kernel=kernel)
  model.load_state_dict(initial.state_dict())
  # Frozen projections can change PyTorch's choice of CPU kernels even
  # inside no_grad. Compare identical weights under the same policy.
  initial.requires_grad_(False)
  model.requires_grad_(False)
  torch.manual_seed(42)
  params = []
  projections = []
  scale = alpha / rank
  for layer in layers(model):
    for linear in [layer.linear1, layer.linear2]:
      limit = 1 / math.sqrt(linear.in_features)
      down = nn.Parameter(torch.empty(rank, linear.in_features).uniform_(-limit, limit))
      up = nn.Parameter(torch.zeros(linear.out_features, rank))
      projections.append((linear, down, up))
      params.extend((down, up))
  optimizer = torch.optim.AdamW(params, lr=0.002)
  initial_factors = tensors(params)
  steps = []
  reports = []
  probe, _ = batch(pairs[:3], config["tie_embeddings"])
  for epoch in range(3):
    with ExitStack() as stack:
      for linear, down, up in projections:
        stack.enter_context(patch.object(linear, "forward", project(linear, down, up, scale)))
      if epoch == 0:
        with torch.no_grad():
          exact(predict(model, probe, kernel), api.logits(initial, probe))
      total, tokens = 0.0, 0
      for start in range(0, len(pairs), 3):
        step = len(steps) + 1
        rate = 0.001 * step if step <= 2 else 0.0002 + 0.0009 * (1 + math.cos(math.pi * (step - 2) / 4))
        optimizer.param_groups[0]["lr"] = rate
        optimizer.zero_grad(set_to_none=True)
        x, y = batch(pairs[start:start + 3], config["tie_embeddings"])
        count = y.ne(-100).sum()
        loss = torch.zeros(())
        for a, b in zip(x.split(2), y.split(2), strict=True):
          with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
            logits = predict(model, a, kernel)
            part = functional.cross_entropy(logits.flatten(0, 1), b.flatten(), reduction="sum") / count
          part.backward()
          loss += part.detach()
        nn.utils.clip_grad_norm_(params, 0.25, error_if_nonfinite=True)
        if step == 1:
          assert all(not p.grad.any() for p in params[::2])
          assert all(p.grad.any() for p in params[1::2])
        else:
          assert all(p.grad.any() for p in params)
        optimizer.step()
        total += loss.item() * count.item()
        tokens += count.item()
        steps.append((gradients(params), tensors(params), deepcopy(optimizer.state_dict())))
      reports.append(f"epoch {epoch+1} updates {step} rows 5 tokens {tokens} completion loss {total/tokens:.8f}")
      separate = predict(model, probe, kernel).detach()

  exact(initial.state_dict(), model.state_dict())
  assert all(p.grad is None for p in model.parameters())
  with torch.no_grad():
    for linear, down, up in projections:
      linear.weight.add_((up @ down) * scale)
    merged = predict(model, probe, kernel)
    torch.testing.assert_close(separate, merged, rtol=2e-5, atol=2e-6)
  return initial_factors, steps, reports, model, probe, merged


def compare(folder, kernel=False, bpe=False, bf16=False, layers_count=2):
  config = dict(width=16, layers=layers_count, heads=2, ff_width=37, context=12,
    vocab_size=258 if bpe else 256, tie_embeddings=bpe)
  torch.manual_seed(73)
  initial = api.create_kernel_transformer("cpu", sys.modules["train_ops"], config) if kernel else (
    api.create_transformer(options=config))
  args = [folder / s for s in ("base.pt", "records.jsonl", "merged.pt")]
  source, data, output = args
  api.save_model(initial, str(source), vocab=vocab if bpe else b"")
  data.write_text("".join(json.dumps(dict(q=p, a=c)) + "\n" for p, c in pairs))
  original = source.read_bytes()
  rank, alpha = 3, 7.5
  factors, steps, reports, model, probe, logits = independent(initial, config, kernel, bf16, rank, alpha)
  options = {**settings, "GOO_PRECISION": "bf16" if bf16 else "fp32",
    "GOO_LORA_RANK": str(rank), "GOO_LORA_ALPHA": str(alpha)}
  trainable = 2 * layers_count * rank * (config["width"] + config["ff_width"])
  frozen = sum(p.numel() for p in initial.parameters())
  header = f"adapter rank {rank} trainable parameters {trainable} frozen parameters {frozen}"
  observed = []
  base = []
  original_step = torch.optim.AdamW.step
  freeze = nn.Module.requires_grad_

  def record_freeze(module, enabled):
    result = freeze(module, enabled)
    if isinstance(module, nn.ModuleDict) and not enabled:
      base.append((module, list(module.parameters())))
    return result

  def check_step(optimizer):
    params = optimizer.param_groups[0]["params"]
    if not observed:
      exact(tensors(params), factors)
    assert all(p.requires_grad for p in params)
    assert sum(p.numel() for p in params) == trainable
    assert len(base) == 1
    network, originals = base[0]
    assert all(not p.requires_grad and p.grad is None for p in originals)
    assert all(p is q for p, q in zip(originals, network.parameters(), strict=True))
    exact(initial.state_dict(), network.state_dict())
    original_step(optimizer)
    exact((gradients(params), tensors(params), optimizer.state_dict()), steps[len(observed)])
    observed.append(True)

  for program in [None, native] if native else [None]:
    with patch.object(nn.Module, "requires_grad_", record_freeze), patch.object(torch.optim.AdamW, "step", check_step):
      lines = run(args, options, program).splitlines()
    assert lines == [header, *reports], (lines, reports)
    if not program:
      assert len(observed) == 6
      network, originals = base[0]
      assert all(p is q for p, q in zip(originals, network.parameters(), strict=True))
      assert all(not m._forward_hooks for m in network.modules())
      exact(initial.state_dict(), network.state_dict())
    saved = read(output)
    exact(saved["weights"], dict(model.state_dict()))
    reopened = api.load_model(str(output)).train().requires_grad_(False)
    with torch.no_grad():
      exact(api.logits(reopened, probe), logits)
    assert (reopened["tokens"].weight is reopened["head"].weight) == bpe
    assert api.bpe_vocabulary(reopened) == (vocab if bpe else b"")
    assert source.read_bytes() == original
  print("kernel" if kernel else "default", "BPE" if bpe else "bytes",
    options["GOO_PRECISION"], header, "gradients, AdamW, base identity and merged scores passed")


def cost_and_selection(folder):
  source, data, valid, output = [folder / s for s in ("source", "train", "valid", "output")]
  args = [source, data, output]
  torch.manual_seed(42)
  api.save_model(api.create_transformer(options=dict(layers=2)), str(source))
  data.write_text('{"prompt":"x=","completion":"x"}\n{"prompt":"y=","completion":"y"}\n')
  valid.write_text('{"prompt":"z=","completion":"z"}\n')
  step = torch.optim.AdamW.step
  measured = []

  def measure(optimizer):
    step(optimizer)
    state = optimizer.state
    tensors = [tensor for entry in state.values() for tensor in entry.values()]
    assert len({t.data_ptr() for t in tensors}) == len(tensors)
    count = sum(p.numel() for p in state)
    storage = sum(t.untyped_storage().nbytes() for t in tensors)
    assert storage == count * 8 + len(state) * 4
    measured.append((count, storage))

  options = dict(GOO_LORA_RANK="4")
  with patch.object(torch.optim.AdamW, "step", measure):
    full = run(args, {})
    weights = read(output)
    adapted = run(args, options)
    first = read(output)
  assert [count for count, _ in measured] == [34304, 1536]
  assert run(args, dict(GOO_LORA_RANK="0")) == full
  exact(weights, read(output))
  assert run(args, {**options, "GOO_LORA_ALPHA": "4"}) == adapted
  exact(first, read(output))
  print("parameter count and AdamW tensor bytes, full then rank 4", measured)
  prefixes = [first]
  losses = []
  for epoch in range(1, 4):
    config = {**options, "GOO_EPOCHS": str(epoch)}
    lines = run(args, config).splitlines()
    if epoch > 1:
      prefixes.append(read(output))
    score = api.evaluate_records(api.load_model(str(output)), str(valid))
    losses.append(score)
  winner = min(range(3), key=lambda i: losses[i]["loss"])
  config["GOO_EVAL_RECORDS"] = str(valid)
  plain = run(args, config).splitlines()
  assert [plain[0], *plain[1::2]] == lines
  exact(prefixes[-1], read(output))
  for i, score in enumerate(losses):
    assert json.loads(plain[2 * i + 2].split(" validation ")[1]) == score
  for program in [None, native] if native else [None]:
    report = run(args, {**config, "GOO_SELECT_EPOCH": "best"}, program).splitlines()
    assert report == [*plain, f"selected epoch {winner + 1}"]
    exact(prefixes[winner], read(output))
  print("merged validation, independent training prefixes and selected epoch", winner + 1)


def failures(folder):
  source, data, valid, output = [folder / s for s in ("source", "train", "valid", "output")]
  args = [source, data, output]
  base = api.load_model(str(source))
  originals = source.read_bytes(), b"unchanged"
  output.write_bytes(originals[1])
  files = set(folder.iterdir())
  enabled = dict(GOO_LORA_RANK="2")
  frozen = []
  freeze = nn.Module.requires_grad_

  def record(module, requires_grad):
    result = freeze(module, requires_grad)
    if isinstance(module, nn.ModuleDict) and not requires_grad:
      frozen.append((module, list(module.parameters())))
    return result

  def preserved():
    assert (source.read_bytes(), output.read_bytes()) == originals
    assert set(folder.iterdir()) == files
    for model, params in frozen:
      assert all(not m._forward_hooks for m in model.modules())
      assert all(p is q for p, q in zip(params, model.parameters(), strict=True))
      exact(model.state_dict(), base.state_dict())

  for config, reason in [
    ({"GOO_LORA_RANK": "-1"}, "GOO_LORA_RANK"),
    ({"GOO_LORA_RANK": "33"}, "cannot exceed 32"),
    ({"GOO_LORA_RANK": "1.5"}, "GOO_LORA_RANK"),
    ({"GOO_LORA_ALPHA": "1"}, "requires a positive"),
    *[({**enabled, "GOO_LORA_ALPHA": a}, "GOO_LORA_ALPHA") for a in ["", "0", "-1", "nan", "inf", "5e-324"]],
  ]:
    assert "updates" not in run(args, config, error=reason)
    preserved()
  if native:
    run(args, dict(GOO_LORA_RANK="33"), native, error="cannot exceed 32")
    preserved()

  with patch.object(nn.Module, "requires_grad_", record):
    for path in (data, valid):
      before = path.read_bytes()
      path.write_bytes(before + b"{}\n")
      options = {**enabled, "GOO_BATCH_SIZE": "1", "GOO_EVAL_RECORDS": str(valid)}
      for program in [None, native] if native else [None]:
        run(args, options, program, error="line")
        preserved()
      path.write_bytes(before)

    step = torch.optim.AdamW.step

    def corrupt(optimizer):
      step(optimizer)
      optimizer.param_groups[0]["params"][1].data.fill_(float("inf"))

    with patch.object(torch.optim.AdamW, "step", corrupt):
      run(args, enabled, error="nonfinite parameter")
    preserved()

    for module, name in [(torch.optim.AdamW, "step"), (torch, "save")]:
      with patch.object(module, name, side_effect=OSError("failed operation")):
        try:
          run(args, enabled)
        except OSError as error:
          assert str(error) == "failed operation"
        else:
          raise AssertionError("lost an error")
      preserved()
  assert len(frozen) == 5
  print("bad settings, late errors, hook removal, restored weights and previous output passed")


with tempfile.TemporaryDirectory(dir=root) as directory:
  folder = Path(directory)
  cost_and_selection(folder)
  failures(folder)
  compare(folder, layers_count=1)
  compare(folder, bpe=True)
  compare(folder, bf16=True)
  if native:
    compare(folder, kernel=True, bpe=True)
