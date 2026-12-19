"""Cross-check Goo transformer configurations with independently built PyTorch models."""

from contextlib import redirect_stdout
from io import StringIO
import os
from pathlib import Path
import subprocess
import sys
from unittest.mock import patch

import torch
from torch import nn
import torch.nn.functional as functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from sums import ordered


root = Path(sys.argv[1]).resolve().parent
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
bytecode = load("byte_lm", sys.argv[1])
apis = [bytecode]
ops = None
if native:
  sys.path.insert(0, str(root))
  ops = load("train_ops", root / "train_ops.so")
  sys.modules["train_ops"] = ops
  apis.append(load("byte_lm", root / "ext/byte_lm.so"))
torch.set_num_threads(1)


def exact(a, b):
  assert type(a) is type(b)
  if torch.is_tensor(a):
    torch.testing.assert_close(a, b, atol=0, rtol=0)
  elif isinstance(a, dict):
    assert a.keys() == b.keys()
    for key in a:
      exact(a[key], b[key])
  elif isinstance(a, (list, tuple)):
    for x, y in zip(a, b, strict=True):
      exact(x, y)
  else:
    assert a == b, (a, b)


def reference(vocab_size, width, heads, layers, ff_width, kernel):
  def layer():
    return nn.TransformerEncoderLayer(
      width, heads, ff_width, dropout=0.0, batch_first=True,
      activation=(lambda x: x.relu().square()) if kernel else functional.gelu,
    )

  model = nn.ModuleDict({
    "tokens": nn.Embedding(vocab_size, width),
    "positions": nn.Embedding(16, width),
  })
  if layers == 1:
    model["layer"] = layer()
  else:
    model["layers"] = nn.ModuleList(layer() for _ in range(layers))
  model["norm"] = nn.RMSNorm(width, eps=1e-5) if kernel else nn.LayerNorm(width)
  model["head"] = nn.Linear(width, vocab_size)
  return model


def predict(model, x, ordered_rms):
  length = x.size(1)
  output = model["tokens"](x) + model["positions"](torch.arange(length))
  mask = nn.Transformer.generate_square_subsequent_mask(length)
  for block in (model["layers"] if "layers" in model else [model["layer"]]):
    output = block(output, src_mask=mask)
  norm = model["norm"]
  if ordered_rms:
    # AdamW amplifies tiny differences near zero. Use the same fixed
    # reduction order as the kernel for this optimizer comparison.
    squares = ordered(output.square()).unsqueeze(-1)
    output = output * (squares / output.size(-1) + norm.eps).rsqrt() * norm.weight
  else:
    output = norm(output)
  return model["head"](output)


def rejected(fn, *args):
  before = torch.get_rng_state()
  with redirect_stdout(StringIO()):
    try:
      fn(*args)
    except (AssertionError, RuntimeError, TypeError, OverflowError):
      exact(torch.get_rng_state(), before)
      return
  raise AssertionError(("invalid model accepted", args))


def options(api):
  defaults = dict(vocab_size=256, width=32, heads=4, layers=1, ff_width=64)
  with patch.dict(os.environ, GOO_WIDTH="7", GOO_LAYERS="3"):
    torch.manual_seed(74)
    old = api.create_model("cpu")
    torch.manual_seed(74)
    new = api.create_transformer("cpu", {})
    assert api.model_config(old) == api.model_config(new) == defaults
    exact(old.state_dict(), new.state_dict())
  if ops:
    torch.manual_seed(123)
    old = api.create_token_kernel_model("cpu", ops, 512)
    torch.manual_seed(123)
    new = api.create_kernel_transformer("cpu", ops, {"vocab_size": 512})
    exact(old.state_dict(), new.state_dict())
  for bad in [None, [], {1: 1}, {"typo": 1}, {"width": 42}, {"width": 48, "heads": 5},
    {"width": 32769}, {"layers": 257}, {"ff_width": 131073}, {"vocab_size": 262145},
    {"vocab_size": 1}, {"heads": 64}, {"heads": 3}]:
    rejected(api.create_transformer, "cpu", bad)
  for key in defaults:
    for value in [True, "4", 4.0, None, -1, 0, 2**40]:
      rejected(api.create_transformer, "cpu", {key: value})
    if ops:
      rejected(api.create_kernel_transformer, "cpu", ops, {key: 0})
  model = api.create_transformer("cpu", {"width": 15, "heads": 3})
  assert api.model_config(model) == {**defaults, "width": 15, "heads": 3, "ff_width": 30}
  print(api.__file__, "validated model options and legacy constructors", flush=True)


def compare(api, config, kernel, clipped, bf16):
  torch.manual_seed(197)
  supplied = config.copy()
  if kernel:
    model = api.create_kernel_transformer("cpu", ops, supplied)
  else:
    model = api.create_transformer("cpu", supplied)
  assert supplied == config == api.model_config(model)
  supplied.clear()
  api.model_config(model).clear()
  assert api.model_config(model) == config
  torch.manual_seed(197)
  control = reference(**config, kernel=kernel)
  exact(model.state_dict(), control.state_dict())
  parameters = list(model.parameters())
  assert len(parameters) == len({p.data_ptr() for p in parameters})
  if config["layers"] > 1:
    assert isinstance(model["layers"], nn.ModuleList)
    assert len(model["layers"]) == config["layers"]
    layers = model["layers"]
    assert not torch.equal(layers[0].linear1.weight, layers[1].linear1.weight)
  vocab = config["vocab_size"]
  probe = torch.randint(vocab, (2, 16))
  changed = probe.clone()
  changed[:, 8:] = (probe[:, 8:] + 1) % vocab
  with torch.no_grad():
    exact(api.logits(model, probe)[:, :8], api.logits(model, changed)[:, :8])
  if not clipped:
    optimizer = torch.optim.AdamW(parameters, lr=0.003)
    expected = torch.optim.AdamW(control.parameters(), lr=0.003)
  for batch, length in [(16, 16), (3, 9)]:
    ids = torch.randint(vocab, (batch, length + 1))
    x, y = ids[:, :-1], ids[:, 1:]
    control.zero_grad(set_to_none=True)
    with torch.autocast("cpu", dtype=torch.bfloat16, enabled=bf16):
      logits = predict(control, x, ordered_rms=kernel and not clipped)
      torch.testing.assert_close(api.logits(model, x), logits)
      loss = functional.cross_entropy(logits.transpose(1, 2), y)
    loss.backward()
    if clipped:
      with torch.no_grad():
        for p in control.parameters():
          p.copy_(p - 0.125 * p.grad.clamp(-1, 1))
      actual = api.train_clipped_fused(model, ops, x, y, 0.125, bf16)
    else:
      expected.step()
      actual = api.train_adamw(model, optimizer, x, y, bf16)
      torch.testing.assert_close(optimizer.state_dict(), expected.state_dict())
    torch.testing.assert_close(actual, loss)
    for name, p in model.named_parameters():
      other = control.get_parameter(name)
      assert p.grad is not None
      torch.testing.assert_close(p.grad, other.grad)
      torch.testing.assert_close(p, other)
  return sum(p.numel() for p in parameters)


for api in apis:
  options(api)
  config = dict(vocab_size=307, width=45, heads=5, layers=3, ff_width=79)
  count = 0
  for kernel in [False, True]:
    for clipped in [False, True]:
      if (kernel or clipped) and not ops:
        continue
      for bf16 in [False, True]:
        compare(api, config, kernel, clipped, bf16)
        count += 1
  print(api.__file__, count, "causal transformer update comparisons passed", flush=True)
large = dict(vocab_size=4096, width=128, heads=8, layers=4, ff_width=512)
size = compare(bytecode, large, kernel=False, clipped=False, bf16=False)
print(size, "parameters matched the PyTorch reference", flush=True)

state = root / "dimensions.pt"
plain = {key: value for key, value in os.environ.items() if not key.startswith("GOO_")}
base = dict(GOO_DEVICE="cpu", GOO_STEPS="5", GOO_SAVE_STATE=str(state),
  GOO_WIDTH="64", GOO_HEADS="8", GOO_LAYERS="2", GOO_FF_WIDTH="192")


def run(config, executable=False):
  env = {**plain, **base, **config, "PYTHONPATH": str(root)}
  if executable and native:
    result = subprocess.run([native], text=True, capture_output=True, env=env)
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout
  log = StringIO()
  with patch.dict(os.environ, env, clear=True), redirect_stdout(log):
    bytecode.main()
  return log.getvalue()


def check_restart(extra, native_first):
  run(extra)
  direct = torch.load(state, weights_only=True)
  for name, expected in [("width", 64), ("heads", 8), ("layers", 2), ("ff_width", 192)]:
    assert direct["settings"][name] == expected
  run({**extra, "GOO_STEPS": "3"}, native_first)
  output = run({**extra, "GOO_STEPS": "2", "GOO_RESUME": str(state)}, not native_first)
  assert "resuming training from step 3" in output
  assert "saved training state at step 5" in output
  exact(torch.load(state, weights_only=True), direct)
  print("five steps exactly matched interrupted training", extra, flush=True)


def reject_setting(config):
  try:
    run(config)
  except (AssertionError, RuntimeError):
    return
  raise AssertionError(config)


if ops:
  check_restart(dict(GOO_SAMPLER="shuffle", GOO_MODEL="kernel", GOO_OPTIMIZER="clipped_sgd",
    GOO_PRECISION="bf16", GOO_LOSS_LAYOUT="flat"), True)
check_restart({}, False)
original = state.read_bytes()
for field, value in [("GOO_WIDTH", "32"), ("GOO_HEADS", "4"), ("GOO_LAYERS", "1"),
  ("GOO_FF_WIDTH", "128"), ("GOO_VOCAB_SIZE", "512")]:
  with patch.object(nn.Module, "load_state_dict", side_effect=LookupError("premature load")):
    reject_setting({"GOO_RESUME": str(state), field: value})
  assert state.read_bytes() == original
for field, value in [("GOO_WIDTH", "0"), ("GOO_HEADS", "6"), ("GOO_LAYERS", "257"),
  ("GOO_FF_WIDTH", "131073"), ("GOO_WIDTH", "-4")]:
  with patch.object(nn, "Embedding", side_effect=LookupError("premature construction")):
    reject_setting({field: value})
  assert state.read_bytes() == original
print("incompatible dimensions and invalid settings kept the saved state intact", flush=True)
