"""Check model export from live Python training and from an AdamW restart."""

from contextlib import redirect_stdout
from copy import deepcopy
from io import StringIO
import json
import os
from pathlib import Path
from pickle import UnpicklingError
import random
import stat
import subprocess
import sys
import tempfile
from unittest.mock import patch

import torch

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from transformer_reference import exact

torch.set_num_threads(1)
module = Path(sys.argv[1]).resolve()
root = module.parent
bytecode = load("byte_lm", module)
apis = [bytecode]
programs = [[sys.executable, str(module)]]
if len(sys.argv) > 2:
  sys.path.insert(0, str(root))
  ops = load("train_ops", root / "train_ops.so")
  sys.modules["train_ops"] = ops
  apis.append(load("byte_lm", root / "ext/byte_lm.so"))
  programs.append([str(Path(sys.argv[2]).resolve())])
clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
clean.update(PYTHONPATH=str(root), GOO_DEVICE="cpu")
vocab = b"GBPE\x01a\x00b\x00"
other = b"GBPE\x01b\x00a\x00"


def read(path):
  return torch.load(path, weights_only=True, map_location="cpu")


def rejected(call):
  try:
    with redirect_stdout(StringIO()):
      call()
  except (TypeError, ValueError, RuntimeError, AssertionError, OverflowError, UnpicklingError):
    return
  raise AssertionError("accepted an invalid model")


def live(api, peer, path, kernel, tied):
  torch.manual_seed(256)
  config = dict(vocab_size=257 if tied else 256, context=5, width=16, heads=2,
    layers=2 if tied else 1, ff_width=37, tie_embeddings=tied)
  model = api.create_kernel_transformer("cpu", ops, config) if kernel else api.create_transformer(options=config)
  # A parameter can be a view. The export must not write out its neighbors.
  weight = model["positions"].weight
  extra = torch.empty(1000, 16)
  extra[7:12].copy_(weight.detach())
  model["positions"].weight = torch.nn.Parameter(extra[7:12])
  api.set_micro_batch_size(model, 1)
  api.set_activation_checkpointing(model, True)
  optimizer = torch.optim.AdamW(model.parameters())
  x = torch.tensor([[97, 98, 0], [5, 2, 1]])
  api.train_adamw(model, optimizer, x, x + 1)
  model["positions"].eval()
  expected = deepcopy(model.state_dict())
  grads = [p.grad.clone() for p in model.parameters()]
  modes = [m.training for m in model.modules()]
  state = deepcopy(optimizer.state_dict())
  cpu = torch.get_rng_state()
  rng = random.getstate()
  rules = vocab if tied else b""
  assert api.save_model(model, str(path), vocab=rules) is None
  assert stat.S_IMODE(path.stat().st_mode) == 0o600
  with patch.object(torch, "load", wraps=torch.load) as load_once:
    loaded = peer.load_model(str(path))
    load_once.assert_called_once_with(str(path), map_location="cpu", weights_only=True, mmap=True)
  exact(cpu, torch.get_rng_state())
  assert rng == random.getstate()
  exact(expected, model.state_dict())
  exact(grads, [p.grad for p in model.parameters()])
  assert modes == [m.training for m in model.modules()]
  exact(state, optimizer.state_dict())
  record = read(path)
  fields = {"format", "version", "variant", "dimensions", "weights"}
  assert set(record) == (fields | {"bpe_vocab"} if tied else fields)
  assert record["format"] == "goo.byte_lm" and record["version"] == 1
  assert record["variant"] == ("kernel" if kernel else "default")
  exact(record["dimensions"], config)
  assert type(record["weights"]) is dict
  exact(record["weights"], dict(expected))
  for tensor in record["weights"].values():
    assert tensor.untyped_storage().nbytes() == tensor.numel() * 4
    assert tensor.device.type == "cpu" and not tensor.requires_grad
  assert (record["weights"]["head.weight"] is record["weights"]["tokens.weight"]) == tied
  assert (loaded["head"].weight is loaded["tokens"].weight) == tied
  assert not any(m.training for m in loaded.modules())
  assert not hasattr(loaded, "goo_micro_batch_size") and not hasattr(loaded, "goo_checkpoint_layer")
  assert all(p.grad is None for p in loaded.parameters())
  assert peer.bpe_vocabulary(loaded) == rules
  exact(expected, loaded.state_dict())
  model.eval()
  exact(api.logits(model, x), peer.logits(loaded, x))
  args = dict(max_new_tokens=6, top_k=5, temperature=0.7, seed=7)
  exact(api.generate(model, x, **args), peer.generate(loaded, x, **args))
  rejected(lambda: api.load_checkpoint(str(path)))
  rejected(lambda: api.load_model(str(path), device="meta"))
  peer.save_model(loaded, str(path))
  assert read(path).get("bpe_vocab", b"") == rules
  fresh = torch.optim.AdamW(loaded.train().parameters())
  assert peer.train_adamw(loaded, fresh, x, x + 1).isfinite()
  assert all(slot["step"].item() == 1 for slot in fresh.state.values())
  exact(read(path)["weights"], dict(expected))


def failures(api, path):
  model = api.create_transformer(options={"vocab_size": 257})
  api.save_model(model, str(path), vocab=vocab)
  model = api.load_model(str(path))
  old = path.read_bytes()
  rejected(lambda: api.save_model(model, ""))
  rejected(lambda: api.save_model(model, str(path), vocab=other))
  fresh = api.create_model()
  for invalid in [vocab, b"invalid"]:
    rejected(lambda: api.save_model(fresh, str(path), invalid))
  rejected(lambda: api.save_model(fresh.double(), str(path)))
  before = set(path.parent.iterdir())
  failure = OSError("interrupted write")

  def stop(record, target):
    Path(target).write_bytes(b"incomplete")
    raise failure

  with patch.object(torch, "save", stop):
    try:
      api.save_model(model, str(path))
    except OSError as error:
      assert error is failure
    else:
      raise AssertionError("write failure did not propagate")
  assert path.read_bytes() == old and set(path.parent.iterdir()) == before
  data = read(path)
  dims = data["dimensions"]
  weights = data["weights"]
  invalid = [
    dict(format="other"), dict(version=2), dict(version=True), dict(variant="other"),
    dict(variant="kernel"), dict(optimizer={}), dict(bpe_vocab=b""),
    dict(bpe_vocab=b"GBPE\x01"), dict(dimensions={**dims, "extra": 4}),
  ]
  for key, value in [("heads", 0), ("layers", 0), ("width", 1.0), ("context", True),
      ("context", 8193), ("tie_embeddings", 1), ("tie_embeddings", True)]:
    invalid.append(dict(dimensions={**dims, key: value}))
  for key, value in [
    ("head.weight", weights["tokens.weight"]),
    ("norm.bias", weights["norm.weight"]),
    ("norm.bias", weights["norm.bias"].double()),
    ("norm.bias", torch.zeros(33)[:32]),
    ("norm.bias", torch.zeros(33)),
    ("extra", torch.zeros(1)),
  ]:
    invalid.append(dict(weights={**weights, key: value}))
  cases = [{**data, **change} for change in invalid]
  cases += [{k: v for k, v in data.items() if k != key} for key in data if key != "bpe_vocab"]
  cases += [{**data, "dimensions": {k: v for k, v in dims.items() if k != key}} for key in dims]
  for bad in cases:
    torch.save(bad, path)
    rejected(lambda: api.load_model(str(path)))


def commands(folder):
  source = folder / "corpus.bin"
  rules = folder / "vocab.bpe"
  checkpoint = folder / "run.pt"
  compact = folder / "model.pt"
  source.write_bytes(b"\x00\x01 \x00c\x00" * 24)
  rules.write_bytes(vocab)
  env = dict(GOO_VOCAB_SIZE="257", GOO_CORPUS=str(source), GOO_CORPUS_FORMAT="u16le",
    GOO_STEPS="2", GOO_SAVE_STATE=str(checkpoint), GOO_BPE_VOCAB=str(rules), GOO_TIE_EMBEDDINGS="1")
  with patch.dict(os.environ, {**clean, **env}, clear=True), redirect_stdout(StringIO()):
    bytecode.main()
  source.unlink()
  rules.unlink()
  with patch.object(torch, "load", wraps=torch.load) as load_once:
    original = bytecode.load_model(str(checkpoint))
    assert load_once.call_count == 1
  data, ids = bytecode.generate_bytes(original, b"abab", max_new_tokens=4)
  original_bytes = checkpoint.read_bytes()
  for index, program in enumerate(programs):
    alias = folder / f"alias_{index}"
    if index == 0:
      alias.hardlink_to(checkpoint)
    else:
      alias.symlink_to(checkpoint)
    run = subprocess.run([*program, "export_model", checkpoint, alias],
      cwd=folder, env=clean, capture_output=True)
    assert run.returncode and b"distinct" in run.stdout + run.stderr
    assert checkpoint.read_bytes() == original_bytes and alias.samefile(checkpoint)
    alias.unlink()
    subprocess.run([*program, "export_model", checkpoint, compact], cwd=folder, env=clean, check=True)
    assert compact.stat().st_size < checkpoint.stat().st_size
    exact(read(compact)["weights"], dict(original.state_dict()))
    assert read(compact)["bpe_vocab"] == vocab
  checkpoint.unlink()
  assert set(folder.iterdir()) == {compact}
  old = compact.read_bytes()
  for program in programs:
    result = subprocess.run([*program, "generate", compact, "abab"], cwd=folder,
      env={**clean, "GOO_NEW_TOKENS": "4"}, capture_output=True, check=True)
    assert json.loads(result.stdout) == {"text": data.decode("utf-8", "replace"), "ids": ids}
  with patch.dict(os.environ, {**clean, "GOO_RESUME": str(compact)}, clear=True):
    rejected(bytecode.main)
  assert compact.read_bytes() == old
  print("standalone tokenizer and generation matched after all training files were removed")


with tempfile.TemporaryDirectory(dir=root) as directory:
  folder = Path(directory)
  path = folder / "model.pt"
  for api, peer in zip(apis, reversed(apis)):
    for kernel in range(len(apis)):
      for tied in [False, True]:
        live(api, peer, path, kernel, tied)
    failures(api, path)
    print(api.__file__, "live export, reload, optimizer, RNG, storage and failures passed")
  path.unlink()
  commands(folder)
