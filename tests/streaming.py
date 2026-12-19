"""Compare the streaming workload with independent whole-file CPU batches."""

from contextlib import redirect_stdout
from io import StringIO
import json
import os
from pathlib import Path
import re
import subprocess
import sys
from unittest.mock import patch

import torch
from torch import nn
import torch.nn.functional as functional


root = Path(sys.argv[1]).resolve().parent
sys.path.insert(0, str(root))
import byte_lm as api

torch.set_num_threads(1)
precision = "bf16" if os.getenv("GOO_PRECISION") == "bf16" else "fp32"
corpus = root / "data.txt"
checkpoint = root / "model.pt"
env = {
  "GOO_DEVICE": "cpu",
  "GOO_MODEL": "default",
  "GOO_OPTIMIZER": "adamw",
  "GOO_PRECISION": precision,
  "GOO_CUDA_GRAPH": "0",
  "GOO_SAMPLER": "stream",
  "GOO_SEED": "42",
  "GOO_SHUFFLE_BATCHES": "16",
  "GOO_CORPUS_FORMAT": "text",
  "GOO_TEXT_FIELD": "text",
  "GOO_CORPUS": str(corpus),
  "GOO_CHECKPOINT": str(checkpoint),
  "GOO_RESUME": "",
  "GOO_SAVE_STATE": "",
  "GOO_SAVE_EVERY": "0",
  "GOO_VOCAB_SIZE": "256",
  "GOO_LOSS_LAYOUT": "sequence",
  "GOO_EVAL_CORPUS": "",
  "GOO_EVAL_EVERY": "0",
  "GOO_TIMING": "1",
  "GOO_STEPS": "1",
  "GOO_CHUNK_CHARS": "1",
}


def shuffled_batches(rows, seed, batches):
  # Compute each position's key directly from its ordinal across passes.
  def key(i):
    mask = (1 << 64) - 1
    x = (seed + (i + 1) * 0x9e3779b97f4a7c15) & mask
    x = ((x ^ (x >> 30)) * 0xbf58476d1ce4e5b9) & mask
    x = ((x ^ (x >> 27)) * 0x94d049bb133111eb) & mask
    return x ^ (x >> 31)

  start = 0
  while True:
    for group in rows.split(16 * batches):
      order = sorted(range(len(group)), key=lambda i: key(start + i))
      yield from group[order].split(16)
      start += len(group)


def train(text, steps, widths, native=False, *, field=None, sampler="stream", seed=42, groups=16):
  corpus.write_bytes(text.encode())
  if field is None:
    normalized = corpus.read_text(encoding="utf-8")
  else:
    with corpus.open(encoding="utf-8") as source:
      texts = [json.loads(line)[field] for line in source]
    normalized = "".join(t.replace("\r\n", "\n").replace("\r", "\n") + "\n" for t in texts)
  data = list(normalized.encode())
  rows = torch.tensor([data[i:i + 17] for i in range(len(data) - 16)])
  torch.manual_seed(seed)
  model = api.create_model("cpu")
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  if sampler == "stream":
    batches = list(rows.split(16))
    probe = batches[0]
    updates = [batches[i % len(batches)] for i in range(steps)]
  elif sampler == "shuffle":
    draws = shuffled_batches(rows, seed, groups)
    updates = [next(draws) for _ in range(steps)]
    probe = updates[0]
  else:
    def draw():
      return rows[torch.randint(len(rows), (16,))]
    probe = draw()
    updates = [draw() for _ in range(steps)]
  examples = sum(len(batch) for batch in updates)
  for batch in updates:
    api.train_adamw(model, optimizer, batch[:, :-1], batch[:, 1:], precision == "bf16")

  def verify(report):
    state = torch.load(checkpoint, weights_only=True)
    torch.testing.assert_close(state, model.state_dict(), atol=0, rtol=0)
    checkpoint.unlink()
    match = re.search(r"training ([\d.]+) s  (\d+) tokens/s", report)
    assert match, report
    seconds, rate = float(match[1]), int(match[2])
    assert (seconds - 5e-7) * (rate - 0.5) <= examples * 16 <= (seconds + 5e-7) * (rate + 0.5)

  # Include both evaluations of the fixed probe in the observed call order.
  expected = [probe, *updates, probe]
  embed = nn.Embedding.forward
  loss = functional.cross_entropy

  def inputs(layer, x):
    if layer.num_embeddings == 256:
      seen_x.append(x.tolist())
    return embed(layer, x)

  def targets(scores, y):
    seen_y.append(y.tolist())
    return loss(scores, y)

  for width in widths:
    seen_x, seen_y = [], []
    options = {
      **env,
      "GOO_STEPS": str(steps),
      "GOO_CHUNK_CHARS": str(width),
      "GOO_CORPUS_FORMAT": "text" if field is None else "jsonl",
      "GOO_TEXT_FIELD": field or "text",
      "GOO_SAMPLER": sampler,
      "GOO_SEED": str(seed),
      "GOO_SHUFFLE_BATCHES": str(groups),
    }
    output = StringIO()
    with patch.dict(os.environ, options), redirect_stdout(output):
      with patch.object(nn.Embedding, "forward", inputs), patch.object(functional, "cross_entropy", targets):
        api.main()
    assert seen_x == [batch[:, :-1].tolist() for batch in expected]
    assert seen_y == [batch[:, 1:].tolist() for batch in expected]
    verify(output.getvalue())
  if native and len(sys.argv) > 2:
    options["GOO_CHUNK_CHARS"] = "3"
    result = subprocess.run([sys.argv[2]], env={**os.environ, **options}, check=True, text=True, stdout=subprocess.PIPE)
    verify(result.stdout)
  print(precision, sampler, options["GOO_CORPUS_FORMAT"], steps, "updates,", examples,
    "sequences, rows, labels, token counts and weights matched")


def check_reader(data, error=None, interrupt=False, *, shuffle=False):
  corpus.write_bytes(data)
  handles = []
  reads = []
  original = open

  def tracked(path, *args, **kwargs):
    file = original(path, *args, **kwargs)
    if path == str(corpus):
      handles.append(file)
      read = file.read

      def bounded(size):
        assert size == 1
        reads.append(size)
        return read(size)

      file.read = bounded
    return file

  output = StringIO()
  options = {**env, "GOO_CHECKPOINT": ""}
  if shuffle:
    options.update(GOO_SAMPLER="shuffle", GOO_SHUFFLE_BATCHES="3")
  with patch.dict(os.environ, options), patch("builtins.open", tracked), redirect_stdout(output):
    try:
      if interrupt:
        with patch.object(torch.optim.AdamW, "step", side_effect=LookupError("training interrupted")):
          api.main()
      else:
        api.main()
    except Exception as caught:
      if type(caught) is not error:
        raise
      if error is AssertionError:
        assert "GOO_CORPUS" in output.getvalue()
    else:
      assert error is None
  assert len(handles) == 1 and handles[0].closed
  if error is None or interrupt:
    assert len(reads) == (64 if shuffle else 32), "read past the first complete group"


def bad_settings(name, value, **settings):
  output = StringIO()
  with patch.dict(os.environ, {**env, **settings, name: value}), redirect_stdout(output):
    try:
      api.main()
    except AssertionError:
      assert name in output.getvalue()
    else:
      raise AssertionError((name, value))


train("A🌎\r\nB\r训练\n" * 4 + "end", 16, [1, 2, 3, 7, 16, 31, 65536], native=True)
train("a" * 17, 3, [1, 32])
train("0123456789abcdef" * 3, 5, [1, 15, 32, 48])
for length in [0, 1, 16]:
  check_reader(b"a" * length, AssertionError)
check_reader(b"a" * 15 + b"\r\n", AssertionError)
check_reader(b"a" * 15 + b"\xff", UnicodeDecodeError)
# Invalid UTF-8 beyond the decoder buffer stays unread on an early stop.
check_reader(b"a" * 131072 + b"\xff")
check_reader(b"a" * 131072, LookupError, interrupt=True)
check_reader(b"a" * 131072 + b"\xff", shuffle=True)
check_reader(b"a" * 131072, LookupError, interrupt=True, shuffle=True)
for value in ["0", "-1", "65537", "4294967297"]:
  bad_settings("GOO_CHUNK_CHARS", value)
bad_settings("GOO_CUDA_GRAPH", "1", GOO_DEVICE="cuda")
bad_settings("GOO_CUDA_GRAPH", "1", GOO_DEVICE="cuda", GOO_SAMPLER="shuffle")
for value in ["", "-1", "+1", "９", "42x", "9223372036854775808", "9" * 5000]:
  bad_settings("GOO_SEED", value)
for value in ["", "0", "-1", "1.5", "257", "4294967297"]:
  bad_settings("GOO_SHUFFLE_BATCHES", value, GOO_SAMPLER="shuffle")
print("streaming errors, early stop and file cleanup matched")

# Compare independent record extraction, random sampling and partial passes.
example = Path(__file__).resolve().parents[1] / "workloads" / "byte_lm" / "train.jsonl"
train(example.read_text(encoding="utf-8"), 3, [1, 4096], native=True, field="text")
train(example.read_text(encoding="utf-8"), 3, [1, 4096], native=True,
  field="text", sampler="shuffle", groups=2)
records = [
  {"id": 1, "body": "A🌍\r\nB\r训练\n", "text": "irrelevant"},
  {"id": 2, "body": ""},
  {"id": 3, "body": "🌊\x00\n\u2028after"},
  {"id": 4, "body": "café\tend"},
]
source = "".join(json.dumps(record, ensure_ascii=i % 2 == 0) + ending
  for i, (record, ending) in enumerate(zip(records, ["\r\n", "\n", "\r", ""])))
train(source, 7, [1, 2, 5, 16, 4096, 65536], native=True, field="body")
train(source, 4, [1], native=True, field="body", sampler="random")
train(source, 9, [1, 5, 31, 65536], native=True, field="body",
  sampler="shuffle", seed=0, groups=1)
train(source, 9, [7], field="body", sampler="shuffle", seed=5, groups=1)
train("🌊 abcde\r\n" * 13 + "xyz", 23, [1, 29, 65536], native=True,
  sampler="shuffle", seed=(1 << 63) - 1, groups=3)
train("a" * 17, 3, [1, 65536], sampler="shuffle", groups=256)
# Fill the maximum group, finish the one-row tail and start a fresh pass.
large = "".join(chr(33 + (i * i + i // 97) % 90) for i in range(4113))
train(large, 258, [1, 65536], native=True, sampler="shuffle", groups=256)
train("0123456789abcdef" * 4, 7, [1, 65], sampler="shuffle", groups=3)
train("0123456789abcdef" * 4, 3, [1], sampler="random", seed=13)
train("0123456789abcdef" * 4, 3, [1], sampler="stream", seed=13)
train('{"text":"0123456789abcdef"}', 3, [1, 17], field="text")
# The first line crosses the reader's 64 KiB block inside a scalar.
wide = '{"text":"' + "x" * (65535 - len('{"text":"')) + '🌊"}\r\n'
train(wide, 2, [3, 4096, 65536], field="text")
# A full pass plus a restart with metadata larger than the whole-file limit.
metadata = "z" * 131072
padded = json.dumps({"text": "a", "meta": metadata}) + "\n"
train(padded * 129, 17, [17], native=True, field="text")


def check_documents(raw, message, *, steps=1, sampler="stream", native=False):
  if raw is None:
    corpus.unlink(missing_ok=True)
  else:
    corpus.write_bytes(raw)
  checkpoint.write_bytes(b"previous")
  options = {
    **env, "GOO_CORPUS_FORMAT": "jsonl", "GOO_SAMPLER": sampler,
    "GOO_STEPS": str(steps), "GOO_CHUNK_CHARS": "2",
    "GOO_SEED": "00042", "GOO_SHUFFLE_BATCHES": "002",
  }
  output = StringIO()
  with patch.dict(os.environ, options), redirect_stdout(output):
    try:
      api.main()
    except AssertionError:
      assert message is not None and message in output.getvalue(), output.getvalue()
      assert str(corpus) in output.getvalue() or "at least" in output.getvalue()
    else:
      assert message is None, output.getvalue()
  if message is not None:
    assert checkpoint.read_bytes() == b"previous"
  else:
    assert torch.load(checkpoint, weights_only=True)
  if native and len(sys.argv) > 2:
    result = subprocess.run([sys.argv[2]], env={**os.environ, **options},
      text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    assert result.returncode != 0 and message in result.stdout, (result.stdout, result.stderr)
    assert checkpoint.read_bytes() == b"previous"
  checkpoint.unlink()


first = b'{"text":"0123456789abcdef0123456789abcde"}\n'
check_documents(first + b'bad', None)
check_documents(None, "line 1 JsonError::Io(IoError::NotFound)")
check_documents(first + b'bad', "line 2 JsonError::InvalidSyntax(0)", steps=2, native=True)
check_documents(first + b'bad', "line 2 JsonError::InvalidSyntax(0)", sampler="random")
check_documents(first + b'bad', "line 2 JsonError::InvalidSyntax(0)", sampler="shuffle")
group = b'{"text":"' + b"x" * 47 + b'"}\n'
check_documents(group + b'bad', None, steps=2, sampler="shuffle")
check_documents(group + b'bad', "line 2 JsonError::InvalidSyntax(0)",
  steps=3, sampler="shuffle", native=True)
check_documents(b'{"text":""}\n', "at least 17")
check_documents(b'', "at least 17", sampler="random")
check_documents(b'{"text":"x"}\n\n', "line 2 JsonError::InvalidSyntax(0)")
check_documents(b'{"text":"\xff"}', "line 1 JsonError::Io(IoError::InvalidUtf8)")
check_documents(b'{"text":"x"}\r\n{"text": null}', "line 2 expected a string field named text")
check_documents(b'{"body":"a"}', "line 1 expected a string field named text")
check_documents(b'{"text":"' + b"z" * (16 * 1024 * 1024) + b'"}', "line 1 JsonError::Io(IoError::TooLarge)")
bad_settings("GOO_CORPUS_FORMAT", "unknown")
bad_settings("GOO_TEXT_FIELD", "", GOO_CORPUS_FORMAT="jsonl")
bad_settings("GOO_CORPUS", "", GOO_CORPUS_FORMAT="jsonl")
print("JSON Lines errors, checkpoint preservation and early stopping matched")
