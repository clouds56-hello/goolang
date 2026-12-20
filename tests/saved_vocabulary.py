"""Packed runs retain exact token meanings when moved between hosts."""

from contextlib import redirect_stdout
from io import StringIO
import json
import os
from pathlib import Path
from pickle import UnpicklingError
import struct
import subprocess
import sys
import tempfile
from unittest.mock import patch

import torch
from torch import nn

sys.path.insert(0, str(Path(__file__).resolve().parent))
from kernels import load
from transformer_reference import exact

root = Path(sys.argv[1]).resolve().parent
native = Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None
bytecode = load("byte_lm", sys.argv[1])
apis = [bytecode]
programs = [[sys.executable, str(Path(sys.argv[1]).resolve())]]
if native:
  sys.path.insert(0, str(root))
  sys.modules["train_ops"] = load("train_ops", root / "train_ops.so")
  apis.append(load("byte_lm", root / "ext/byte_lm.so"))
  programs.append([native])
torch.set_num_threads(1)
clean = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
clean["PYTHONPATH"] = str(root)
scratch = tempfile.TemporaryDirectory(dir=root)
root = Path(scratch.name)

# The first two rules learn "ab" and "abab". Two more produce 海.
magic = b"GBPE\x01"
rules = [(97, 98), (256, 256), (0xe6, 0xb5), (258, 0xb7)]
vocab = magic + b"".join(struct.pack("<HH", *pair) for pair in rules)
pieces = [bytes([i]) for i in range(256)]
for left, right in rules:
  pieces.append(pieces[left] + pieces[right])
words = root / "vocab.bpe"
source = root / "train.bin"
valid = root / "valid.bin"
state = root / "run.pt"
weights = root / "raw.pt"
words.write_bytes(vocab)
source.write_bytes(struct.pack("<7H", 257, 256, 32, 259, 32, 255, 10) * 31)
valid.write_bytes(struct.pack("<6I", 259, 257, 32, 258, 32, 10) * 3)
base = dict(GOO_CORPUS=str(source), GOO_CORPUS_FORMAT="u16le", GOO_EVAL_CORPUS=str(valid),
  GOO_EVAL_FORMAT="u32le", GOO_BPE_VOCAB=str(words), GOO_STEPS="5", GOO_SEED="42",
  GOO_CONTEXT="5", GOO_WIDTH="16", GOO_BATCH_SIZE="4", GOO_SAMPLER="shuffle",
  GOO_SAVE_STATE=str(state), GOO_CHECKPOINT=str(weights), GOO_TIE_EMBEDDINGS="1",
  GOO_MODEL="kernel" if native else "default")


def run(executable=False, **options):
  env = {**clean, **base, **options}
  if executable and native:
    result = subprocess.run([native], env=env, cwd=root, text=True, capture_output=True)
    assert result.returncode == 0, result.stdout + result.stderr
    return result.stdout
  out = StringIO()
  with patch.dict(os.environ, env, clear=True), redirect_stdout(out):
    bytecode.main()
  return out.getvalue()


def rejected(call):
  try:
    with redirect_stdout(StringIO()):
      call()
  except (RuntimeError, AssertionError, TypeError, ValueError):
    return
  raise AssertionError("accepted invalid tokenizer or model")


def read():
  return torch.load(state, map_location="cpu", weights_only=True)


assert "validation loss" in run()
direct = read()
assert direct["settings"]["vocab_size"] == len(pieces)
assert direct["settings"]["bpe_vocab"] == vocab
assert str(words) not in str(direct["settings"])
run(GOO_STEPS="2")
before = state.read_bytes()
alias = root / "alias"
hard = root / "hard"
alias.symlink_to(words)
os.link(words, hard)
manifest = root / "shards.json"
manifest.write_text(json.dumps([{"path": source.name, "format": "u16le"}, {"path": words.name}]))
with patch.object(nn, "Embedding", side_effect=LookupError("premature model")):
  for options in [
    dict(GOO_CHECKPOINT=str(hard)), dict(GOO_SAVE_STATE=str(alias)), dict(GOO_RESUME=str(words)),
    dict(GOO_CORPUS=str(words)), dict(GOO_EVAL_CORPUS=str(hard)), dict(GOO_VOCAB_SIZE="261"),
    dict(GOO_CORPUS_FORMAT="text"), dict(GOO_EVAL_FORMAT="jsonl"),
    dict(GOO_CORPUS_FORMAT="shards", GOO_CORPUS=str(manifest)),
    dict(GOO_BPE_VOCAB=str(root / "absent")),
  ]:
    rejected(lambda: run(**options))
  assert words.read_bytes() == vocab
  for bad in [b"", magic + b"x", magic + bytes(4 * 65281), magic + struct.pack("<HH", 256, 0)]:
    words.write_bytes(bad)
    rejected(run)
  words.write_bytes(vocab)
assert state.read_bytes() == before
# A path can change. A different set of rules of equal size cannot.
moved = root / "moved.bpe"
moved.write_bytes(vocab.replace(b"a\x00b\x00", b"b\x00a\x00"))
assert moved.read_bytes() != vocab and moved.stat().st_size == words.stat().st_size
resume = dict(GOO_STEPS="3", GOO_RESUME=str(state))
with patch.object(nn.Module, "load_state_dict", side_effect=LookupError("premature weights")):
  for path in ["", str(moved)]:
    rejected(lambda: run(**resume, GOO_BPE_VOCAB=path, GOO_VOCAB_SIZE="260"))
assert state.read_bytes() == before
moved.write_bytes(vocab)
run(True, **resume, GOO_BPE_VOCAB=str(moved), GOO_VOCAB_SIZE="260")
exact(direct, read())
manifest.write_text(json.dumps([{"path": source.name, "format": "u16le"}]))
run(GOO_CORPUS=str(manifest), GOO_CORPUS_FORMAT="shards", GOO_STEPS="1",
  GOO_SAVE_STATE=str(root / "manifest.pt"), GOO_CHECKPOINT="")
for path in [alias, hard, words, moved, manifest, source, valid]:
  path.unlink()
print("matched the restart, checked packed inputs, protected vocabulary files and removed originals", flush=True)

prompt = "ababab 海"
prefix = [257, 256, 32, 259]
settings = dict(max_new_tokens=6, temperature=0.8, top_k=260, seed=21)
invalid = root / "invalid.pt"
sample = None
for api in apis:
  model = api.load_checkpoint(str(state))
  assert api.bpe_vocabulary(model.to("cpu")) == vocab
  config = api.model_config(model)
  raw = api.load_weights(str(weights), config, variant=base["GOO_MODEL"])
  assert api.bpe_vocabulary(raw) == b""
  rejected(lambda: api.make_text_collator(raw))
  examples = [{"prompt": "ab", "completion": "ab海"}, {"prompt": "a", "completion": "b"}]
  batch = api.make_text_collator(model)(examples)
  exact(batch, api.make_text_collator(raw, vocab=vocab)(examples))
  assert batch[0].tolist() == [[256, 256], [97, 0]]
  assert batch[1].tolist() == [[256, 259], [98, -100]]
  rejected(lambda: api.make_text_collator(model, vocab=vocab.replace(b"a", b"c")))
  rejected(lambda: api.generate_bytes(raw, b"hello"))
  expected = api.generate(model, torch.tensor([prefix]), **settings)[0].tolist()
  result = api.generate_bytes(model, prompt.encode(), **settings)
  assert api.generate_bytes(model, prompt.encode(), use_cache=True, **settings) == result
  short = api.generate_bytes(model, b"ab", 6)
  assert api.generate_bytes(model, b"ab", 6, use_cache=True) == short
  assert result == (b"".join(pieces[i] for i in expected), expected)
  if sample is None:
    sample = result
  assert result == sample
  assert api.generate_bytes(model, b"\xffabab", 0) == (b"\xffabab", [255, 257])
  for options in [dict(seed=-1), dict(stop_id=260), dict(max_new_tokens=2097152),
    dict(temperature=float("nan")), dict(top_k=261)]:
    rejected(lambda: api.generate_bytes(model, prompt.encode(), **options))
  rejected(lambda: api.generate_bytes(model, b""))
  for bad in [None, 1, b"", b"invalid", magic, vocab[:-1], bytearray(vocab)]:
    torch.save({**direct, "settings": {**direct["settings"], "bpe_vocab": bad}}, invalid)
    try:
      rejected(lambda: api.load_checkpoint(str(invalid)))
    except UnpicklingError:
      # Some PyTorch versions filter empty bytes and bytearray in
      # the weights-only loader before Goo examines the dictionary.
      assert type(bad) is bytearray or bad == b""
  # Force a learned ID and test stopping with a prompt already ending in it.
  with torch.no_grad():
    model["head"].bias[259] = 1e5
  assert api.generate_bytes(model, prompt.encode(), 6, stop_id=259) == (
    prompt.encode() + pieces[259], prefix + [259])
  legacy = api.create_model()
  assert api.bpe_vocabulary(legacy) == b""
  assert api.generate_bytes(legacy, b"\xffa", 0) == (b"\xffa", [255, 97])
  print(api.__file__, "checked saved and missing tokenizers, raw bytes and seeded sampling", flush=True)

forced = root / "forced.pt"
direct["model"]["head.bias"][259] = 1e5
torch.save(direct, forced)
for program in programs:
  env = dict(clean, GOO_BPE_VOCAB="missing.bpe", GOO_NEW_TOKENS="6", GOO_TOP_K="260")
  for path, flags, wanted in [
    (state, dict(GOO_TEMPERATURE="0.8", GOO_SEED="21"), sample),
    (forced, dict(GOO_STOP_ID="259"), (prompt.encode() + pieces[259], prefix + [259])),
  ]:
    result = subprocess.run([*program, "generate", path, prompt], env={**env, **flags}, cwd=root,
      capture_output=True)
    assert result.returncode == 0, (result.stdout, result.stderr)
    assert json.loads(result.stdout) == {"text": wanted[0].decode("utf-8", "replace"), "ids": wanted[1]}
print("isolated generation matched exact bytes and IDs on every host", flush=True)
scratch.cleanup()
