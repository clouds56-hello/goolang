"""Exercise restart, shifted labels and generation on the same CUDA device."""

from copy import deepcopy
import importlib.util
import os
from pathlib import Path
import subprocess
import sys

import torch
from torch import nn
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from transformer_reference import causal_scores, exact, reference


def load(name, path):
  spec = importlib.util.spec_from_file_location(name, path)
  api = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(api)
  return api


root = Path(sys.argv[1]).resolve()
precision = os.environ.get("GOO_PRECISION", "fp32")
assert precision in ("fp32", "bf16")
bf16 = precision == "bf16"
torch.set_num_threads(1)


def restart():
  # Finish each executable before opening a CUDA context in this client.
  corpus = root / "corpus.txt"
  corpus.write_text("A small boat drifts along the river. 水上的小船\n" * 17, encoding="utf-8")
  env = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
  env.update(GOO_DEVICE="cuda", GOO_PRECISION=precision, GOO_ATTENTION="sdpa",
    GOO_BATCH_SIZE="5", GOO_LAYERS="2", GOO_WIDTH="64", GOO_CONTEXT="32",
    GOO_TIE_EMBEDDINGS="1", GOO_ACTIVATION_CHECKPOINTING="1", GOO_MICRO_BATCH_SIZE="2",
    GOO_SEED="902", GOO_LOSS_LAYOUT="flat", GOO_WARMUP_STEPS="2", GOO_DECAY_END="8",
    GOO_MAX_GRAD_NORM="0.4", GOO_CORPUS=str(corpus), GOO_SAVE_EVERY="2")
  bytecode = [sys.executable, "-I", root / "byte_lm.pyc"]
  native = [root / "trainer"]

  def train(program, steps, path, resume=False):
    settings = dict(env, GOO_STEPS=str(steps), GOO_SAVE_STATE=str(path))
    if resume:
      settings.update(GOO_RESUME=str(path))
    report = subprocess.run(program, check=True, env=settings, text=True, stdout=subprocess.PIPE)
    assert "fixed batch loss" in report.stdout, report.stdout
    data = torch.load(path, map_location="cpu", weights_only=True)
    assert data["cuda_rng"].numel() and data["settings"]["device"] == "cuda:0"
    return data

  baseline = train(bytecode, 7, root / "full.pt")
  assert baseline["step"] == 7
  for start, finish, first in [(native, bytecode, 3), (bytecode, native, 5)]:
    path = root / "restart.pt"
    partial = train(start, first, path)
    assert partial["step"] == first
    assert not torch.equal(partial["cuda_rng"], baseline["cuda_rng"])
    resumed = train(finish, 7 - first, path, resume=True)
    exact(resumed, baseline)
    print(precision, first, "+", 7 - first, "restart matched", len(resumed["model"]),
      "weights and", len(resumed["optimizer"]["state"]), "AdamW states, input and CUDA RNG")


def strict_restart():
  # Reproduce the shape where seeding alone produced different BF16 runs.
  corpus = root / "long.txt"
  corpus.write_bytes((b"One small reproducible CUDA experiment.\n" + bytes(range(32, 127))) * 100)
  env = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
  env.update(GOO_DEVICE="cuda", GOO_PRECISION=precision, GOO_ATTENTION="sdpa",
    GOO_BATCH_SIZE="4", GOO_LAYERS="4", GOO_WIDTH="128", GOO_CONTEXT="512",
    GOO_SEED="42", GOO_CORPUS=str(corpus), GOO_DETERMINISTIC="1",
    CUBLAS_WORKSPACE_CONFIG=":4096:8")
  bytecode = [sys.executable, "-I", root / "byte_lm.pyc"]
  native = [root / "trainer"]

  def train(program, steps, path, resume=False):
    settings = dict(env, GOO_STEPS=str(steps), GOO_SAVE_STATE=str(path))
    if resume:
      settings["GOO_RESUME"] = str(path)
    subprocess.run(program, check=True, env=settings, text=True, stdout=subprocess.PIPE)
    data = torch.load(path, map_location="cpu", weights_only=True)
    assert data["settings"]["loss_layout"] == "flat"
    assert data["settings"]["deterministic"] is True
    assert data["settings"]["cublas_workspace"] == env["CUBLAS_WORKSPACE_CONFIG"]
    return data

  baseline = train(bytecode, 67, root / "long.pt")
  assert baseline["step"] == 67
  for start, finish, first in [(native, bytecode, 23), (bytecode, native, 35)]:
    path = root / "long_restart.pt"
    assert train(start, first, path)["step"] == first
    exact(train(finish, 67 - first, path, resume=True), baseline)
    print(precision, first, "+", 67 - first, "strict SDPA restart matched every field")

  original = path.read_bytes()
  settings = dict(env, GOO_STEPS="1", GOO_RESUME=str(path), GOO_SAVE_STATE=str(path),
    CUBLAS_WORKSPACE_CONFIG=":16:8")
  error = subprocess.run(bytecode, env=settings, text=True, capture_output=True)
  assert error.returncode and "settings or corpus" in error.stdout + error.stderr, error
  assert path.read_bytes() == original


def gradients(api):
  config = dict(vocab_size=89, context=64, width=64, heads=4, layers=2, ff_width=128)
  torch.manual_seed(831)
  control = reference(**config, kernel=False).to("cuda")
  model = api.create_transformer("cuda", config)
  model.load_state_dict(control.state_dict())
  api.set_attention(model, "sdpa")
  # The sequence loss uses a CUDA reduction without a deterministic implementation.
  api.set_loss_layout(model, "flat")
  api.set_activation_checkpointing(model, True)
  api.set_micro_batch_size(model, 2)
  api.set_max_grad_norm(model, 0.25)
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.001)
  expected = torch.optim.AdamW(control.parameters(), lr=0.001)
  for _ in range(3):
    ids = torch.randint(89, (5, 33), device="cuda")
    x, y = ids[:, :-1], ids[:, 1:].clone()
    y[2:4] = -100
    y[0, :8] = -100
    expected.zero_grad(set_to_none=True)
    losses = []
    for rows, labels in zip(x.split(2), y.split(2), strict=True):
      with torch.autocast("cuda", dtype=torch.bfloat16, enabled=bf16):
        logits = causal_scores(control, rows, False)
        loss = functional.cross_entropy(logits.flatten(0, 1), labels.flatten(), reduction="sum")
        loss = loss / y.ne(-100).sum()
      loss.backward()
      losses.append(loss.detach())
    norm = nn.utils.clip_grad_norm_(control.parameters(), 0.25, error_if_nonfinite=True)
    expected.step()
    actual = api.train_adamw(model, optimizer, x, y, bf16)
    exact(actual, sum(losses))
    exact(api.last_grad_norm(model), norm)
    for name, parameter in model.named_parameters():
      exact(parameter.grad, control.get_parameter(name).grad)
    exact(model.state_dict(), control.state_dict())
    exact(optimizer.state_dict(), expected.state_dict())

  prompt = x[:2]
  tokens = prompt
  with torch.no_grad():
    for _ in range(12):
      scores = causal_scores(control, tokens, False)[:, -1]
      tokens = torch.cat((tokens, scores.argmax(-1, keepdim=True)), dim=1)
  saved = torch.cuda.get_rng_state()
  for cache in [True, False]:
    exact(api.generate(model, prompt, 12, use_cache=cache), tokens)
    assert model.training
    exact(torch.cuda.get_rng_state(), saved)
  print(api.__file__, precision, "3 SDPA updates matched all gradients, moments and greedy IDs")


def repeat(api):
  # At longer contexts SDPA backward can vary despite resetting the seed.
  torch.manual_seed(42)
  config = dict(vocab_size=256, context=512, width=128, layers=4, tie_embeddings=False)
  model = api.create_transformer("cuda", config)
  api.set_loss_layout(model, "flat")
  api.set_attention(model, "sdpa")
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  losses = []
  for _ in range(67):
    ids = torch.randint(256, (4, 513), device="cuda")
    loss = api.train_adamw(model, optimizer, ids[:, :-1], ids[:, 1:], bf16)
    losses.append(loss.detach())
  return torch.stack(losses), model.state_dict(), optimizer.state_dict(), torch.cuda.get_rng_state()


def external_model(api):
  class Head(nn.Module):
    def __init__(self):
      super().__init__()
      self.embed = nn.Embedding(43, 16)
      self.output = nn.Linear(16, 43)

    def forward(self, input_ids):
      # Bound autocast's parameter cache to a single forward pass.
      with torch.autocast("cuda", enabled=bf16, dtype=torch.bfloat16):
        return dict(logits=self.output(self.embed(input_ids)))

  torch.manual_seed(731)
  model = Head().cuda()
  reference = deepcopy(model)
  optimizer = torch.optim.SGD(model.parameters(), lr=0.01)
  other = torch.optim.SGD(reference.parameters(), lr=0.01)
  batches = [dict(input_ids=torch.randint(43, (n, width), device="cuda"))
    for n, width in [(3, 9), (1, 5), (2, 11)]]
  report = api.train_epoch(model, optimizer, iter(batches), accumulate=2)
  assert report["tokens"] == 48 and report["updates"] == 2
  for group in [batches[:2], batches[2:]]:
    other.zero_grad(set_to_none=True)
    count = 0
    for batch in group:
      ids = batch["input_ids"]
      logits = reference(ids)["logits"][:, :-1].float()
      labels = ids[:, 1:]
      loss = functional.cross_entropy(logits.flatten(0, 1), labels.flatten(), reduction="sum")
      count += labels.numel()
      loss.backward()
    for p in reference.parameters():
      p.grad.div_(count)
    other.step()
  exact(model.state_dict(), reference.state_dict())
  assert api.evaluate(model, iter(batches))["tokens"] == 48
  print(api.__file__, precision, "external model matched partial accumulation and validation")


restart()
strict_restart()
print(torch.__version__, torch.cuda.get_device_name())
torch.use_deterministic_algorithms(True)
baseline = None
for folder, suffix in [(root, "pyc"), (root / "ext", "so")]:
  api = load("byte_lm", folder / ("byte_lm." + suffix))
  gradients(api)
  if baseline is None:
    baseline = repeat(api)
  exact(repeat(api), baseline)
  print(api.__file__, precision, "67 deterministic SDPA losses, weights, moments and RNG matched")
  external_model(load("causal_epoch", folder / ("causal_epoch." + suffix)))
