"""Compare masked completion metrics to independent unpadded predictions."""

from contextlib import redirect_stdout
from copy import deepcopy
from io import StringIO
import json
import math
import os
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
from unittest.mock import patch

import torch
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from transformer_reference import exact, predict, reference

torch.set_num_threads(1)
module = Path(sys.argv[1]).resolve()
root = module.parent
bytecode = load("byte_lm", module)
apis = [bytecode]
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
if native:
  sys.path.insert(0, str(root))
  ops = load("train_ops", root / "train_ops.so")
  sys.modules["train_ops"] = ops
  apis.append(load("byte_lm", root / "ext/byte_lm.so"))
clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
clean.update(PYTHONPATH=str(root), GOO_DEVICE="cpu")
vocab = b"GBPE\x01a\0b\0\0\x01\0\x01"
pairs = [("ab", "ab"), ("a", "bab"), ("abc", "海\n"), ("a", "\0"), ("abab", "ab\0")]


def write(path, rows):
  path.write_text("\n".join(json.dumps(dict(q=p, a=c, extra=None)) for p, c in rows), encoding="utf-8")


def direct(model, bpe, kernel):
  # One context per row. For BPE these IDs are hand-encoded, including
  # the example in which encoding the joined fields would give 257.
  ids = [
    ([256], [256]), ([97], [98, 256]), ([256, 99], [230, 181, 183, 10]),
    ([97], [0]), ([257], [256, 0]),
  ] if bpe else [(list(p.encode()), list(c.encode())) for p, c in pairs]
  total, correct, whole, count = 0., 0, 0, 0
  with torch.no_grad():
    for prompt, answer in ids:
      inputs = torch.tensor([prompt + answer[:-1]])
      scores = predict(model, inputs, kernel)[0, len(prompt) - 1:]
      target = torch.tensor(answer)
      total += functional.cross_entropy(scores, target, reduction="none").double().sum().item()
      matches = scores.argmax(1) == target
      correct += matches.sum().item()
      whole += int(matches.all())
      count += len(answer)
  return dict(rows=len(ids), tokens=count, correct_tokens=correct, correct_rows=whole, loss=total/count)


def check(actual, expected):
  values = {**actual}
  loss = values.pop("loss")
  assert type(loss) is float and math.isclose(loss, expected["loss"], abs_tol=2e-6), (loss, expected)
  assert all(type(n) is int for n in values.values())
  assert values == {k: v for k, v in expected.items() if k != "loss"}, (actual, expected)


def reject(f, *args, **kwargs):
  try:
    f(*args, **kwargs)
  except ValueError as error:
    return str(error)
  raise AssertionError("accepted invalid record scoring input")


def compare(api, path, kernel, bpe):
  torch.manual_seed(7)
  config = dict(width=16, heads=2, ff_width=23, layers=2, context=10,
    tie_embeddings=True, vocab_size=258 if bpe else 256)
  model = api.create_kernel_transformer("cpu", ops, config) if kernel else api.create_transformer(options=config)
  api.set_micro_batch_size(model, 1)
  api.set_activation_checkpointing(model, True)
  optimizer = torch.optim.AdamW(model.parameters())
  x = torch.tensor([[97, 0, 98], [0, 99, 101]])
  api.train_adamw(model, optimizer, x, x + 1)
  other = reference(**config, kernel=kernel)
  other.load_state_dict(model.state_dict())
  expected = direct(other.eval(), bpe, kernel)
  model["positions"].eval()
  modes = [m.training for m in model.modules()]
  weights = deepcopy(model.state_dict())
  grads = [p.grad.clone() for p in model.parameters()]
  state = deepcopy(optimizer.state_dict())
  rng = torch.get_rng_state()
  write(path, pairs)
  settings = dict(prompt_field="q", completion_field="a", vocab=vocab if bpe else b"")

  def state_intact():
    exact(rng, torch.get_rng_state())
    exact(modes, [m.training for m in model.modules()])
    exact(grads, [p.grad for p in model.parameters()])
    exact(weights, model.state_dict())
    exact(state, optimizer.state_dict())

  def observe(layer, inputs):
    assert not layer.training and not torch.is_grad_enabled()
    assert not torch.is_autocast_enabled("cpu")
    torch.rand(1)

  hook = model["head"].register_forward_pre_hook(observe)
  for size in [1, 2, 5, 4096]:
    with torch.autocast("cpu", dtype=torch.bfloat16):
      scores = api.evaluate_records(model, str(path), batch_size=size, **settings)
      assert torch.is_autocast_enabled("cpu")
    check(scores, dict(expected, batches=math.ceil(5/size)))
    state_intact()
  hook.remove()

  failure = LookupError("scoring failed")

  def stop(layer, inputs):
    torch.rand(1)
    raise failure

  hook = model["head"].register_forward_pre_hook(stop)
  try:
    api.evaluate_records(model, str(path), **settings)
  except LookupError as error:
    assert error is failure
  else:
    raise AssertionError("lost an exception from the model")
  hook.remove()
  state_intact()
  assert api.evaluate_records(model, str(path), **settings) == scores
  for bad in [0, -1, 4097, 2**32 + 1]:
    reject(api.evaluate_records, model, str(path), bad, **settings)
  if bpe:
    reject(api.evaluate_records, model, str(path), prompt_field="q", completion_field="a")
    model.goo_bpe_vocab = vocab
    assert api.evaluate_records(model, str(path), 5, "q", "a") == scores
    reject(api.evaluate_records, model, str(path), 5, "q", "a", vocab.replace(b"a", b"c"))
  path.write_bytes(path.read_bytes() + b"\n{")
  assert "line 6" in reject(api.evaluate_records, model, str(path), 2, **settings)
  path.write_bytes(b"")
  assert "one record" in reject(api.evaluate_records, model, str(path), **settings)
  path.unlink()
  reject(api.evaluate_records, model, str(path), **settings)
  state_intact()


def ties(api, path):
  model = api.create_model()
  with torch.no_grad():
    for p in model.parameters():
      p.zero_()
  write(path, [("xxx", "\0"), ("x", "\0y\0"), ("xx", "z")])
  scores = api.evaluate_records(model, str(path), 3, "q", "a")
  check(scores, dict(rows=3, tokens=5, batches=1, correct_tokens=3, correct_rows=1, loss=math.log(256)))
  model["head"].bias.data[1] = float("nan")
  assert "nonfinite" in reject(api.evaluate_records, model, str(path), 3, "q", "a")


def commands(folder):
  base, train, valid, final = [folder / s for s in ["base.pt", "train.jsonl", "valid.jsonl", "final.pt"]]
  model = bytecode.create_transformer(options=dict(vocab_size=258, tie_embeddings=True))
  bytecode.save_model(model, str(base), vocab)
  write(train, [("a", "abab"), ("ab", "c"), ("b", "a")])
  write(valid, pairs)
  env = {**clean, "GOO_PROMPT_FIELD": "q", "GOO_COMPLETION_FIELD": "a",
    "GOO_BATCH_SIZE": "2", "GOO_EPOCHS": "3", "GOO_ACTIVATION_CHECKPOINTING": "1"}
  cmd = ["fine_tune", str(base), str(train), str(final)]

  def invoke(args, options, program=None, error=None):
    if program:
      result = subprocess.run([program, *args], env=options, text=True, capture_output=True, cwd=folder)
      assert result.returncode == 0, result.stdout + result.stderr
      return result.stdout
    with redirect_stdout(StringIO()) as out, patch.dict(os.environ, options, clear=True):
      with patch.object(sys, "argv", [str(module), *args]):
        try:
          runpy.run_path(str(module), run_name="__main__")
        except (RuntimeError, AssertionError):
          if not error:
            raise
          assert error in out.getvalue(), out.getvalue()
        else:
          assert not error, out.getvalue()
    return out.getvalue()

  training = invoke(cmd, env).splitlines()
  expected = torch.load(final, weights_only=True)
  for program in [None, native] if native else [None]:
    lines = invoke(cmd, {**env, "GOO_EVAL_RECORDS": str(valid)}, program).splitlines()
    assert lines[::2] == training and len(lines) == 6
    for i, entry in enumerate(lines[1::2], 1):
      metrics = json.loads(entry.removeprefix(f"epoch {i} validation "))
      assert metrics["rows"] == 5 and metrics["batches"] == 3 and metrics["tokens"] == 10
    exact(expected, torch.load(final, weights_only=True))
    actual = json.loads(invoke(["score_records", str(final), str(valid)], env, program))
    assert actual == metrics
    assert actual == bytecode.evaluate_records(bytecode.load_model(str(final)), str(valid), 2, "q", "a")
  previous = final.read_bytes()
  for link in [base, train, final]:
    invoke(cmd, {**env, "GOO_EVAL_RECORDS": str(link)}, error="distinct")
  alias = folder / "alias"
  alias.hardlink_to(train)
  invoke(cmd, {**env, "GOO_EVAL_RECORDS": str(alias)}, error="distinct")
  valid.write_bytes(valid.read_bytes() + b"\n{}")
  invoke(cmd, {**env, "GOO_EVAL_RECORDS": str(valid)}, error="line 6")
  assert previous == final.read_bytes()
  print("epoch reports, standalone scores, subsequent updates and failed publication matched")


with tempfile.TemporaryDirectory(dir=root) as directory:
  folder = Path(directory)
  data = folder / "examples.jsonl"
  for api in apis:
    for kernel in [False, True] if native else [False]:
      for bpe in [False, True]:
        compare(api, data, kernel, bpe)
    ties(api, data)
    print(api.__file__, "unpadded metrics, ties, modes, gradients, RNG and exception recovery passed")
  commands(folder)
