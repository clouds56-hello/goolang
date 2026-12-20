"""Exercise local Transformers files without downloading a model or tokenizer."""

import argparse
from contextlib import contextmanager
import gc
from importlib.metadata import requires
import json
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
from unittest.mock import patch
import weakref

import safetensors
from safetensors.torch import save_file
import torch
from transformers import LlamaConfig, LlamaForCausalLM


parser = argparse.ArgumentParser()
parser.add_argument("root")
parser.add_argument("--cuda", action="store_true")
args = parser.parse_args()
if args.root != "installed":
  sys.path.insert(0, str(Path(args.root).resolve()))
import rotary_lm as api

sys.path.insert(0, str(Path(__file__).resolve().parent))
from llama_directory_export import check_export
sys.path.pop(0)

if args.root == "installed":
  assert Path(api.__file__).is_relative_to(sys.prefix)
  assert requires("rotary_lm") == ["torch"]
device = "cuda" if args.cuda else "cpu"
torch.set_num_threads(1)
torch.use_deterministic_algorithms(True)


def guide():
  rfc = Path(__file__).resolve().parents[1] / "rfcs/0246-local-llama-directories.md"
  example = rfc.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
  exec(compile(example, str(rfc), "exec"), {})


def make_model(tied, dtype=torch.float32):
  torch.manual_seed(524)
  config = LlamaConfig(vocab_size=83, hidden_size=48, num_attention_heads=4, num_key_value_heads=2,
    intermediate_size=65, num_hidden_layers=2, max_position_embeddings=64, pad_token_id=0,
    rope_parameters=dict(rope_type="default", rope_theta=50000.0), tie_word_embeddings=tied)
  config._attn_implementation = "eager"
  return LlamaForCausalLM(config).to(dtype)


def exact(actual, expected):
  torch.testing.assert_close(actual, expected, rtol=0, atol=0)


def rejected(path, part):
  try:
    api.from_llama_dir(path)
  except ValueError as error:
    assert part in str(error), (part, str(error))
    return
  raise AssertionError(f"expected loading failure mentioning {part}")


@contextmanager
def watch_shards(root):
  # Check the lifetime of real tensors, including during exception unwinding.
  original = safetensors.safe_open
  pending, opened = [], []
  active = []

  class Watch:
    def __init__(self, path, **kw):
      assert not active and path.parent == root
      assert all(ref() is None for ref in pending)
      self.file = original(path, **kw)
      opened.append(path.name)

    def __enter__(self):
      active.append(self)
      self.reader = self.file.__enter__()
      return self

    def __exit__(self, *info):
      assert active.pop() is self
      return self.file.__exit__(*info)

    def metadata(self):
      return self.reader.metadata()

    def keys(self):
      return self.reader.keys()

    def get_tensor(self, name):
      tensor = self.reader.get_tensor(name)
      pending.append(weakref.ref(tensor))
      return tensor

  with patch.object(safetensors, "safe_open", Watch):
    yield opened
  gc.collect()
  assert not active and all(ref() is None for ref in pending)


def compare(folder, tied, dtype, split):
  net = make_model(tied, dtype)
  net.save_pretrained(folder, max_shard_size="17KB" if split else "2MB")
  before = {path: path.read_bytes() for path in folder.iterdir()}
  rng = torch.get_rng_state()
  with watch_shards(folder) as calls, torch.inference_mode(), patch.dict(sys.modules, {"transformers": None}):
    model = api.from_llama_dir(folder if split else str(folder), compact_attention=True, checkpoint_blocks=True)
  exact(torch.get_rng_state(), rng)
  assert len(calls) == len(set(calls)) == len(list(folder.glob("*.safetensors")))
  assert (len(calls) > 1) == split
  assert (model.tokens.weight is model.head.weight) == tied
  assert model.training and model.config["compact_attention"] and model.checkpoint_blocks
  assert all(p.device.type == "cpu" and p.dtype == dtype and not p.is_inference() for p in model.parameters())
  exported = api.llama_state_dict(model)
  exact(exported, net.state_dict())
  net.load_state_dict(exported, strict=True)
  model = api.move_decoder(model, device)
  net.to(device)
  ids = torch.randint(1, 83, (2, 9), device=device)
  with torch.no_grad():
    expected = net(input_ids=ids, use_cache=False).logits
    actual = model(ids)
    limit = {torch.float32: 1e-5, torch.float16: 0.002, torch.bfloat16: 0.012}[dtype]
    torch.testing.assert_close(actual, expected, rtol=limit, atol=limit)
    worst = float((actual - expected).abs().max())
  opt = torch.optim.AdamW(model.parameters(), lr=0.001)
  model(ids).float().square().mean().backward()
  assert all(p.grad is not None for p in model.parameters())
  if dtype == torch.float32:
    opt.step()
    assert not torch.equal(model.head.weight.detach().cpu(), exported["lm_head.weight"])
  else:
    with torch.no_grad():
      model.head.weight.zero_()
  for path, contents in before.items():
    assert path.read_bytes() == contents
  print(device, dtype, "tied", tied, len(calls), "files, strict reload, maximum logit error", worst)


def failures(root):
  source = make_model(True)
  single = root / "single"
  source.save_pretrained(single, max_shard_size="1MB")
  file = single / "model.safetensors"
  config = single / "config.json"
  raw_config = config.read_bytes()
  original = safetensors.safe_open

  @contextmanager
  def changed(path, **options):
    with original(path, **options) as source_file:
      yield source_file
    path.touch()

  with patch.object(safetensors, "safe_open", changed):
    rejected(single, "changed")
  weights = {k: v.clone() for k, v in source.state_dict().items()}
  save_file(weights, file)
  exact(api.llama_state_dict(api.from_llama_dir(single)), source.state_dict())
  rejected(None, "path")
  rejected(root / "absent", "directory")
  rejected(file, "directory")
  for text, why in [('{"x":0,"x":1}', "duplicate"), ('{"x":NaN}', "nonfinite"),
      ("[]", "object"), ("{", "invalid"), ('{"model_type":"other"}', "Llama")]:
    config.write_text(text)
    rejected(single, why)
  config.write_text(json.dumps(json.loads(raw_config) | dict(num_hidden_layers=2**40)))
  rejected(single, "missing model weight")
  config.write_bytes(raw_config)
  key = "model.layers.0.self_attn.q_proj.weight"
  q = weights[key]
  for change, reason in [
    (dict(extra=q.clone()), "unexpected"), ({"lm_head.weight": weights["lm_head.weight"] + 1}, "equal tied"),
    ({key: q[:2].clone()}, "invalid weight"), ({key: q.half()}, "dtype"),
    ({key: q * float("inf")}, "nonfinite"), ({key: q * float("nan")}, "nonfinite"),
  ]:
    save_file(weights | change, file)
    rejected(single, reason)
  save_file(weights, file, metadata={"format": "tf"})
  rejected(single, "PyTorch")
  save_file({name: value for name, value in weights.items() if name != key}, file)
  rejected(single, "missing model weight")
  file.write_bytes(b"invalid")
  rejected(single, "could not load")
  file.unlink()
  rejected(single, "exactly one")
  source.save_pretrained(single, max_shard_size="1MB")
  folder = root / "split"
  source.save_pretrained(folder, max_shard_size="17KB")
  index = folder / "model.safetensors.index.json"
  original = json.loads(index.read_text())
  mapping = original["weight_map"]
  first = folder / mapping[key]
  second = next(path for path in folder.glob("*.safetensors") if path != first)
  both = folder / "model.safetensors"
  both.touch()
  rejected(folder, "exactly one")
  both.unlink()
  for changes, reason in [
    (dict(weight_map={}), "weight_map"), (dict(metadata=None), "metadata"),
    (dict(metadata=dict(total_size=True)), "total_size"),
    (dict(metadata=dict(total_parameters=1)), "total_parameters"),
    (dict(weight_map=mapping | {"unknown": first.name}), "unexpected weight"),
    (dict(weight_map={k: v for k, v in mapping.items() if k != key}), "missing weight"),
    (dict(weight_map=mapping | {key: None}), "shard name"),
    (dict(weight_map=mapping | {key: "missing.safetensors"}), "local model file"),
    (dict(weight_map=mapping | {key: "../single/model.safetensors"}), "local model file"),
    (dict(weight_map=mapping | {key: str(file)}), "local model file"),
    (dict(weight_map=mapping | {key: second.name}), "weight"),
  ]:
    index.write_text(json.dumps(original | changes))
    rejected(folder, reason)
  index.write_text(json.dumps(original))
  first.unlink()
  first.symlink_to(file)
  rejected(folder, "local model file")
  first.unlink()
  first.hardlink_to(second)
  rejected(folder, "duplicate model file")
  print("invalid paths, metadata, keys, values, links and missing files rejected")


guide()
with TemporaryDirectory() as tmp:
  root = Path(tmp).resolve()
  for tied in (False, True):
    for split in (False, True):
      compare(root / f"model-{tied}-{split}", tied, torch.float32, split)
  for dtype in (torch.float16, torch.bfloat16):
    if args.cuda and dtype == torch.bfloat16 and not torch.cuda.is_bf16_supported():
      continue
    compare(root / f"model-{dtype}", False, dtype, True)
  failures(root)
  check_export(api, device, root)
print("local Llama directories passed", device, api.__file__)
