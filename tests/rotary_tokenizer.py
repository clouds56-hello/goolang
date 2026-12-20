"""Compare local tokenizer inputs to independent Tokenizers and PyTorch calls."""

from hashlib import sha256
import json
from pathlib import Path
from struct import pack
import sys
from unittest.mock import patch

import torch
from tokenizers import Tokenizer, models, normalizers, pre_tokenizers, processors

from rotary_reference import Reference
from rotary_sampling import sample
from rotary_streaming import Stream, read_ids

ENV = dict(GOO_PYTHON=sys.executable)


def fixture(path):
  tokens = ["[UNK]", "red", "blue", "green", "🦀", "猫", "[BOS]", "[EOS]"]
  codec = Tokenizer(models.WordLevel(dict(zip(tokens, range(len(tokens)))), unk_token="[UNK]"))
  codec.normalizer = normalizers.Sequence([normalizers.NFKC(), normalizers.Lowercase()])
  codec.pre_tokenizer = pre_tokenizers.WhitespaceSplit()
  codec.add_tokens(["<added>"])
  codec.add_special_tokens(["[BOS]", "[EOS]"])
  codec.post_processor = processors.TemplateProcessing(
    single="[BOS] $A [EOS]", special_tokens=[("[BOS]", 6), ("[EOS]", 7)])
  codec.enable_padding(length=16)
  codec.enable_truncation(max_length=4)
  codec.save(str(path))
  codec.no_padding()
  codec.no_truncation()
  return codec


def check_encoding(command, folder, path, codec, name, records, fmt, native, special=True, lines=True):
  source = folder / f"{name}.txt"
  output = folder / f"{name}.{fmt}"
  text = "\r\n".join(records)
  source.write_bytes(text.encode())
  data = records if lines else [text]
  ids = [i for record in data for i in codec.encode(record, add_special_tokens=special).ids]
  unit = "H" if fmt == "u16le" else "I"
  settings = ENV if special else dict(ENV, GOO_ADD_SPECIAL_TOKENS="0")
  action = "encode_lines" if lines else "encode_text"
  previous = (path.read_bytes(), source.read_bytes())
  output.write_bytes(b"old")
  report = command(settings, [action, fmt, path, source, output], native=native)
  assert report == [f"encoded {len(ids)} tokens in {len(data)} records as {fmt}",
    f"vocab_size {max(codec.get_vocab().values()) + 1} tokenizer_sha256 {sha256(previous[0]).hexdigest()}"]
  assert output.read_bytes() == pack(f"<{len(ids)}{unit}", *ids)
  assert output.stat().st_mode & 0o777 == 0o600
  assert previous == (path.read_bytes(), source.read_bytes())
  return output


def training(command, compare, folder, path, codec, device, native):
  records = ["RED Ｂｌｕｅ green", "猫 🦀 <added>", "red Blue <added>", "green 🦀 猫", "blue red red"]
  train = check_encoding(command, folder, path, codec, "train", records * 5, "u16le", native)
  valid = check_encoding(command, folder, path, codec, "valid", records[::-1] * 2, "u32le", False)
  assert len(read_ids(train)) == 125
  data = Stream([train], [valid], shuffle=True, group=3, vocab=codec.get_vocab_size())
  compare(folder, train, valid, False, data)
  prompt = check_encoding(command, folder, path, codec, "prompt", ["red 猫"], "u16le", False, lines=False)
  checkpoint = folder / "trained.pt"
  state = torch.load(checkpoint, weights_only=True)
  control = Reference(**state["settings"]["config"]).to(device)
  control.load_state_dict(state["model"])
  control.eval()
  ids = torch.tensor([codec.encode("red 猫").ids], device=device)
  expected = sample(control, ids, None, 10, 12, 0.8, 4, 73)
  output = folder / "reply.u16le"
  for compiled in [False, True] if native else [False]:
    settings = dict(ENV, GOO_TOP_K="4", GOO_NEW_TOKENS="12", GOO_TEMPERATURE="0.8", GOO_SEED="73")
    command(settings, ["generate_ids", "u16le", checkpoint, prompt, output], native=compiled)
    assert read_ids(output) == expected[0].tolist()
  print(device, "local tokenizer, packed updates, cross-host restart and 12 generated IDs passed")


def edges(folder, command, path, codec, native):
  records = ["", "🦀 猫", "Ｇｒｅｅｎ\tBlue", "red\0blue", "with <added>", "red " * 18000, "", "red"]
  records.extend(["red 猫", "", "<added> ＢＬＵＥ"] * 4100)
  for compiled in [False, True] if native else [False]:
    check_encoding(command, folder, path, codec, "long", records, "u32le", compiled)
    check_encoding(command, folder, path, codec, "plain", records[:5], "u16le", compiled, special=False)
    check_encoding(command, folder, path, codec, "document", records[:5], "u32le", compiled, lines=False)

  # Normalization and whitespace splitting can hide newline mistakes.
  # Give each original byte its own ID to distinguish LF, CRLF and bare CR.
  alphabet = sorted(pre_tokenizers.ByteLevel.alphabet())
  binary = Tokenizer(models.BPE({ch: i for i, ch in enumerate(alphabet)}, []))
  binary.pre_tokenizer = pre_tokenizers.ByteLevel(add_prefix_space=False)
  saved = folder / "bytes.json"
  binary.save(str(saved))
  samples = ["\r", "a\rb", "red\x00", "\t🦀", "end\r"]
  check_encoding(command, folder, saved, binary, "newlines", samples, "u16le", native)
  check_encoding(command, folder, saved, binary, "exact", samples, "u16le", False, lines=False)
  source = folder / "last.txt"
  source.write_bytes(b"blue\n\nred\r\n")
  output = folder / "last.u16le"
  command(ENV, ["encode_lines", "u16le", path, source, output])
  assert read_ids(output) == [i for item in ("blue", "", "red") for i in codec.encode(item).ids]

  # Use a sparse vocabulary to distinguish the largest ID from the number of entries.
  wide = folder / "wide.json"
  raw = json.loads(Tokenizer(models.WordLevel({"small": 0, "high": 1})).to_str())
  for top in [65535, 65536, 262143]:
    raw["model"]["vocab"]["high"] = top
    wide.write_text(json.dumps(raw))
    fmt = "u32le" if top > 65535 else "u16le"
    check_encoding(command, folder, wide, Tokenizer.from_file(str(wide)), "high",
      ["high", "small"], fmt, native and top == 65536)
    if top > 65535:
      source.write_text("small")
      command(ENV, ["encode_text", "u16le", wide, source, output], error="use u32le")
  print("large records, UTF-8, line boundaries, special tokens, added tokens and wide IDs passed")


def failures(folder, command, path, native):
  source, output, bad = [folder / name for name in ("input", "output", "bad.json")]
  source.write_bytes(b"red")
  output.write_bytes(b"old")
  bad.write_bytes(b"{")
  args = ["encode_lines", "u16le", path, source, output]

  def reject(error, paths=args, settings=ENV, compiled=False):
    before = {p: p.read_bytes() for p in folder.iterdir() if p.is_file()}
    entries = set(folder.iterdir())
    command(settings, paths, native=compiled, error=error)
    assert entries == set(folder.iterdir())
    assert all(p.read_bytes() == data for p, data in before.items())

  reject("expected encode_text", args[:-1])
  reject("u16le or u32le", ["encode_lines", "bytes", *args[2:]])
  reject("local tokenizer", [*args[:3], folder / "missing", output])
  reject("keep tokenizer", [*args[:-1], path])
  reject("keep tokenizer", [*args[:3], path, output])
  for link, create in [("hard", Path.hardlink_to), ("symbolic", Path.symlink_to)]:
    alias = folder / link
    create(alias, source)
    reject("keep tokenizer", [*args[:-1], alias])
  reject("could not encode input", [*args[:2], bad, source, output])
  reject("GOO_ADD_SPECIAL_TOKENS", settings=dict(ENV, GOO_ADD_SPECIAL_TOKENS="yes"))
  with patch.dict(sys.modules, {"tokenizers": None}):
    reject("install tokenizers")
  with patch.object(Path, "replace", side_effect=OSError("rename interrupted")):
    reject("rename interrupted")

  invalid = json.loads(Tokenizer(models.WordLevel({"red": 0, "blue": 1})).to_str())
  invalid["model"]["vocab"]["blue"] = 262144
  bad.write_text(json.dumps(invalid))
  reject("tokenizer vocabulary", [*args[:2], bad, source, output])
  dropout = Tokenizer(models.BPE({"r": 0, "e": 1}, [], dropout=0.1))
  dropout.save(str(bad))
  reject("BPE dropout", [*args[:2], bad, source, output])
  wrong = Tokenizer(models.WordLevel({"red": 0, "blue": 1}))
  wrong.post_processor = processors.TemplateProcessing(single="$A [X]", special_tokens=[("[X]", 5)])
  wrong.save(str(bad))
  reject("outside tokenizer vocabulary", [*args[:2], bad, source, output])

  source.write_bytes(b"")
  reject("at least one encoded token")
  reject("at least one encoded token", ["encode_text", *args[1:]], dict(ENV, GOO_ADD_SPECIAL_TOKENS="0"))
  source.write_bytes(b"red blue\n" * 10000 + b"\xff\n")
  reject("utf-8")
  if native:
    reject("utf-8", compiled=True)
  print("protected inputs and output, failed publication, invalid tokenizers and late UTF-8 errors passed")


def check_tokenizer(folder, command, compare, device, native):
  path = folder / "tokenizer.json"
  codec = fixture(path)
  if device == "cpu":
    edges(folder, command, path, codec, native)
    failures(folder, command, path, native)
  training(command, compare, folder, path, codec, device, native)
