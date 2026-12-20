"""Check inference against an independent CPU model, sampler and saved weights."""

from contextlib import redirect_stdout
from copy import deepcopy
from io import StringIO
import json
import math
import os
from pathlib import Path
import subprocess
import sys
from unittest.mock import patch

import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from generation_cache import check_cache
from transformer_reference import exact, predict, reference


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
clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
clean["PYTHONPATH"] = str(root)


def rejected(call):
  with redirect_stdout(StringIO()):
    try:
      call()
    except (AssertionError, RuntimeError, TypeError, ValueError, OverflowError):
      return
  raise AssertionError("invalid input accepted")


@torch.no_grad()
def reference_ids(control, prompt, steps, kernel, temperature, k, seed, stop=-1):
  ids = prompt.clone()
  rng = torch.Generator().manual_seed(seed)
  done = torch.zeros(len(prompt), dtype=torch.bool)
  context = control["positions"].num_embeddings
  for _ in range(steps):
    scores = predict(control, ids[:, -context:], ordered_rms=kernel)[:, -1].double()
    if temperature == 0 or k == 1:
      choice = scores.argmax(dim=-1)
    else:
      if k:
        scores, indices = scores.topk(k)
      probs = torch.softmax(scores / temperature, dim=-1)
      choice = torch.multinomial(probs, 1, generator=rng)
      if k:
        choice = indices.gather(1, choice)
      choice = choice.squeeze(1)
    choice[done] = stop
    done |= choice == stop
    ids = torch.cat([ids, choice[:, None]], dim=1)
    if done.all():
      break
  return ids


def trajectories(api, model, control, kernel):
  vocabulary = control["tokens"].num_embeddings
  prompt = torch.arange(84).view(3, 28)[:, ::2].remainder(vocabulary)
  prompt[0, -1] = vocabulary - 1
  before = prompt.clone()
  control.eval()
  rng = torch.get_rng_state()
  for x in (prompt[:, -1:], prompt[:, :4], prompt):
    for temp, top_k in [(0.0, 0), (0.8, 0), (0.7, 11), (1.3, 1), (0.9, vocabulary)]:
      seed = 2**63 - 1
      expected = reference_ids(control, x, 9, kernel, temp, top_k, seed)
      options = dict(max_new_tokens=9, seed=seed, top_k=top_k, temperature=temp)
      for _ in range(2):
        ids = api.generate(model, x, **options)
        exact(expected, ids)
        assert ids.data_ptr() != x.data_ptr()
  copy = api.generate(model, prompt, 0)
  exact(copy, prompt)
  copy.fill_(0)
  exact(before, prompt)
  exact(torch.get_rng_state(), rng)


def modes(api, model):
  # A user can sample from a live trainer with mixed modes and gradients.
  model.train()
  model["head"].eval()
  flags = [m.training for m in model.modules()]
  for p in model.parameters():
    p.grad = torch.randn_like(p)
  gradients = [p.grad for p in model.parameters()]
  saved = [g.clone() for g in gradients]
  state = deepcopy(model.state_dict())
  prompt = torch.tensor([[2, 3, 5], [7, 9, 12]])
  before = torch.get_rng_state()
  seen = []

  def observe(layer, args):
    assert not torch.is_grad_enabled() and not torch.is_autocast_enabled("cpu")
    assert not any(m.training for m in model.modules())
    assert args[0].shape == (2, layer.in_features)
    seen.append(torch.rand(()).item())

  def unchanged():
    assert [m.training for m in model.modules()] == flags
    exact(state, model.state_dict())
    exact(before, torch.get_rng_state())
    for p, g, value in zip(model.parameters(), gradients, saved, strict=True):
      assert p.grad is g
      exact(p.grad, value)

  hook = model["head"].register_forward_pre_hook(observe)
  with torch.autocast("cpu", dtype=torch.bfloat16):
    api.generate(model, prompt, 8, temperature=0.5)
    assert torch.is_autocast_enabled("cpu")
  assert len(seen) == 8
  unchanged()
  failure = LookupError("interrupt generation")

  def fail(layer, args):
    raise failure

  error_hook = model["head"].register_forward_pre_hook(fail)
  try:
    api.generate(model, prompt, 2)
  except LookupError as error:
    assert error is failure
  else:
    raise AssertionError("generation error swallowed")
  finally:
    error_hook.remove()
    hook.remove()
  unchanged()


def batched_stops(api):
  model = api.create_model()
  choices = iter([[1, 2], [3, 4], [5, 1]])

  def force(layer, args, output):
    output.fill_(-10)
    output[torch.arange(2), next(choices)] = 10
    return output

  hook = model["head"].register_forward_hook(force)
  try:
    # A stop ID in the prompt is data. The first row finishes at step 1.
    result = api.generate(model, torch.tensor([[1], [1]]), 11, stop_id=1)
    choices = iter([[1, 2], [3, 4], [5, 1]])
    exact(result, api.generate(model, torch.tensor([[1], [1]]), 11, stop_id=1, use_cache=True))
  finally:
    hook.remove()
  exact(result, torch.tensor([[1, 1, 1, 1], [1, 2, 4, 1]]))
  assert result.untyped_storage().nbytes() == result.numel() * 8


def invalid(api, model):
  x = torch.tensor([[1, 2]])
  size = model["tokens"].num_embeddings
  for bad in [
    None, [1], x[0], x.unsqueeze(0), x[:0], x[:, :0], x.int(), x.float(), x.to_sparse(),
    x.to("meta"), torch.tensor([[-1]]), torch.tensor([[size]]),
  ]:
    rejected(lambda: api.generate(model, bad))
  for key, values in {
    "seed": [-1, 2**63, True], "max_new_tokens": [-1, 2**32 + 1, 1.2],
    "stop_id": [-2, size], "top_k": [-1, size + 1, 2**32 + 1],
    "temperature": [-1.0, math.inf, math.nan], "use_cache": [None, 1, "yes"],
  }.items():
    for value in values:
      rejected(lambda: api.generate(model, x, **{key: value}))


def train(kernel):
  variant = "kernel" if kernel else "default"
  corpus = root / (variant + ".txt")
  path = root / (variant + ".pt")
  weights = root / (variant + "_weights.pt")
  corpus.write_bytes(b"tiny sample text to train\n" * 3)
  config = dict(width=24, layers=2, context=5, heads=3, ff_width=51, vocab_size=256)
  options = {"GOO_" + key.upper(): str(value) for key, value in config.items()}
  options.update(GOO_MODEL=variant, GOO_STEPS="5", GOO_BATCH_SIZE="7", GOO_MICRO_BATCH_SIZE="4",
    GOO_CORPUS=str(corpus), GOO_SAVE_STATE=str(path), GOO_CHECKPOINT=str(weights))
  with patch.dict(os.environ, {**clean, **options}, clear=True), redirect_stdout(StringIO()):
    bytecode.main()
  corpus.unlink()
  original = path.read_bytes()
  state = torch.load(path, weights_only=True)
  control = reference(kernel=kernel, **config)
  control.load_state_dict(state["model"])
  for api in apis:
    rng = torch.get_rng_state()
    model = api.load_checkpoint(str(path))
    restored = api.load_weights(str(weights), config, variant=variant)
    exact(torch.get_rng_state(), rng)
    for loaded in (model, restored):
      assert api.model_config(loaded) == config
      assert not any(layer.training for layer in loaded.modules())
      exact(state["model"], loaded.state_dict())
    trajectories(api, model, control, kernel)
    x = torch.tensor([[3, 2]])
    exact(api.generate(model, x, 6, use_cache=True), reference_ids(control, x, 6, kernel, 0, 0, 42))
    modes(api, model)
    invalid(api, model)
    rejected(lambda: api.load_checkpoint(str(weights)))
    rejected(lambda: api.load_checkpoint(str(path), device="meta"))
    rejected(lambda: api.load_weights(str(weights), {}, variant=variant))
    rejected(lambda: api.load_weights(str(weights), config, variant="other"))
    print(api.__file__, variant, "predictions, weights, modes, RNG and errors passed", flush=True)
  assert original == path.read_bytes()
  return path, control.eval()


def invalid_states(api, path):
  base = torch.load(path, weights_only=True)
  bad = root / "invalid.pt"
  for update in [
    {"version": 3}, {"version": True}, {"settings": None}, {"settings": {}},
    {"settings": {**base["settings"], "model": "bad"}},
    {"settings": {**base["settings"], "heads": True}}, {"model": {}},
  ]:
    torch.save({**base, **update}, bad)
    rejected(lambda: api.load_checkpoint(str(bad)))
  layer = "tokens.weight"
  embedding = base["model"][layer]
  for value in (None, embedding[:2], embedding.double(), embedding.to_sparse(), embedding.to("meta")):
    torch.save({**base, "model": {**base["model"], layer: value}}, bad)
    rejected(lambda: api.load_checkpoint(str(bad)))


def older_state(api):
  # The original settings only named the variant. No dimension fields.
  path = root / "original.pt"
  control = reference(256, 32, 4, 1, 64, False).eval()
  torch.save({"version": 1, "settings": {"model": "default"}, "model": control.state_dict()}, path)
  model = api.load_checkpoint(str(path))
  exact(control.state_dict(), model.state_dict())
  prompt = torch.tensor([[1, 2, 3]])
  exact(api.generate(model, prompt), reference_ids(control, prompt, 32, False, 0, 0, 42))


def packed(api):
  config = dict(vocab_size=1033, context=1, width=16, heads=2, layers=1, ff_width=32)
  control = reference(kernel=False, **config)
  model = api.create_transformer(options=config)
  model.load_state_dict(control.state_dict())
  trajectories(api, model, control, False)
  path = root / "packed.pt"
  torch.save({"version": 1, "settings": {**config, "model": "default"}, "model": model.state_dict()}, path)
  exact(api.load_checkpoint(str(path)).state_dict(), control.state_dict())
  return path


def command(path, control, program, kernel, cached):
  text = "⚡" if cached else "Three ⚡"
  x = torch.tensor([list(text.encode())])
  expected = reference_ids(control, x, 11, kernel, 0.8, 13, 57)
  original = path.read_bytes()
  env = {**clean, "GOO_NEW_TOKENS": "11", "GOO_TEMPERATURE": "0.8", "GOO_TOP_K": "13",
    "GOO_SEED": "57", "GOO_CORPUS": "absent.txt", "GOO_SAVE_STATE": str(path), "GOO_CHECKPOINT": str(path)}
  if cached:
    env["GOO_KV_CACHE"] = "1"
  result = subprocess.run([*program, "generate", path, text], cwd=root, env=env, capture_output=True)
  assert result.returncode == 0, result.stdout + result.stderr
  output = json.loads(result.stdout)
  assert output["ids"] == expected[0].tolist()
  assert output["text"] == bytes(output["ids"]).decode("utf-8", "replace")
  assert original == path.read_bytes()


def invalid_command(program, path):
  args = ["generate", path, "hello"]
  for argv, overrides, message in [
    (["generate", path, ""], {}, "nonempty prompt"),
    (args, {"GOO_TEMPERATURE": "nan"}, "GOO_TEMPERATURE"),
    (args, {"GOO_STOP_ID": "-2"}, "GOO_STOP_ID"),
    (args, {"GOO_KV_CACHE": "yes"}, "GOO_KV_CACHE"),
    (args, {}, "byte vocabulary"),
  ]:
    run = subprocess.run([*program, *argv], cwd=root, env={**clean, **overrides}, capture_output=True)
    assert run.returncode and message.encode() in run.stdout + run.stderr, (run.stdout, run.stderr)


programs = [[sys.executable, str(Path(sys.argv[1]).resolve())]]
if native:
  programs.append([native])
for api in apis:
  check_cache(api, ops, reference_ids)
for kernel in [False, True] if ops else [False]:
  path, control = train(kernel)
  for program in programs:
    for cached in (False, True):
      command(path, control, program, kernel, cached)
  if not kernel:
    for api, program in zip(apis, programs, strict=True):
      invalid_states(api, path)
      older_state(api)
      invalid_command(program, packed(api))
      batched_stops(api)
print("generation, stopping, packed IDs and CLI passed", flush=True)
