"""Compare the streaming workload with independent whole-file CPU batches."""

from contextlib import redirect_stdout
from io import StringIO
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
corpus = root / "data.txt"
checkpoint = root / "model.pt"
env = {
  "GOO_DEVICE": "cpu",
  "GOO_MODEL": "default",
  "GOO_OPTIMIZER": "adamw",
  "GOO_PRECISION": "fp32",
  "GOO_CUDA_GRAPH": "0",
  "GOO_SAMPLER": "stream",
  "GOO_CORPUS": str(corpus),
  "GOO_CHECKPOINT": str(checkpoint),
  "GOO_TIMING": "1",
  "GOO_STEPS": "1",
  "GOO_CHUNK_CHARS": "1",
}


def train(text, steps, widths, native=False):
  corpus.write_bytes(text.encode())
  data = list(corpus.read_text(encoding="utf-8").encode())
  rows = torch.tensor([data[i:i + 17] for i in range(len(data) - 16)])
  batches = list(rows.split(16))
  updates = [batches[i % len(batches)] for i in range(steps)]
  examples = sum(len(batch) for batch in updates)
  torch.manual_seed(42)
  model = api.create_model("cpu")
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  for batch in updates:
    api.train_step(model, optimizer, batch[:, :-1], batch[:, 1:])

  def verify(report):
    state = torch.load(checkpoint, weights_only=True)
    torch.testing.assert_close(state, model.state_dict(), atol=0, rtol=0)
    checkpoint.unlink()
    match = re.search(r"training ([\d.]+) s  (\d+) tokens/s", report)
    assert match, report
    seconds, rate = float(match[1]), int(match[2])
    assert (seconds - 5e-7) * (rate - 0.5) <= examples * 16 <= (seconds + 5e-7) * (rate + 0.5)

  # Include both evaluations of the fixed probe in the observed call order.
  expected = [batches[0], *updates, batches[0]]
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
    options = {**env, "GOO_STEPS": str(steps), "GOO_CHUNK_CHARS": str(width)}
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
  print(steps, "updates,", examples, "sequences, rows, labels, token counts and weights matched")


def check_reader(data, error=None, interrupt=False):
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
    assert len(reads) == 32, "read past the first complete block"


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
for value in ["0", "-1", "65537", "4294967297"]:
  bad_settings("GOO_CHUNK_CHARS", value)
bad_settings("GOO_CUDA_GRAPH", "1", GOO_DEVICE="cuda")
print("streaming errors, early stop and file cleanup matched")
