"""Compare per-row completion statistics with independent log probabilities."""

from copy import deepcopy
import json
import math
from pathlib import Path
from unittest.mock import patch

import torch
from torch import nn

from rotary_loss import reject
from transformer_reference import exact


def row_result(row, scores, targets):
  # Use log_softmax and gather in double precision on individual rows.
  chosen = scores.double().log_softmax(-1).gather(1, targets[:, None])
  hits = int((scores.argmax(-1) == targets).sum())
  logp = chosen.sum().item()
  return dict(row=row, tokens=len(targets), correct_tokens=hits, exact=hits == len(targets),
    log_probability=logp, loss=-logp / len(targets))


def verify(records, report, expected, batches, tolerance=2e-6):
  tokens = sum(r["tokens"] for r in expected)
  summary = dict(batches=batches, rows=len(expected), tokens=tokens,
    correct_tokens=sum(r["correct_tokens"] for r in expected),
    correct_rows=sum(r["exact"] for r in expected),
    loss=-sum(r["log_probability"] for r in expected) / tokens)
  for actual, wanted in zip([*records, report], [*expected, summary], strict=True):
    assert actual.keys() == wanted.keys(), actual
    for key, value in wanted.items():
      if type(value) is float:
        assert math.isclose(actual[key], value, rel_tol=tolerance, abs_tol=tolerance), (key, actual, wanted)
      else:
        exact(actual[key], value)


def generators():
  return [torch.get_rng_state(), *(torch.cuda.get_rng_state_all() if torch.cuda.is_initialized() else [])]


class Probe(nn.Module):
  def __init__(self, device, dtype):
    super().__init__()
    self.table = nn.Embedding(9, 9, device=device, dtype=dtype)
    with torch.no_grad():
      self.table.weight[0].zero_()
    self.table.eval()
    self.table.weight.grad = torch.randn_like(self.table.weight)
    self.widths = []

  def forward_hidden(self, input_ids, offset, attention_mask=None):
    assert not torch.is_grad_enabled() and not any(p.training for p in self.modules())
    torch.rand(1)
    torch.rand(1, device=input_ids.device)
    return self.table(input_ids) + offset

  def project(self, hidden):
    self.widths.append(len(hidden))
    return hidden


def check_scoring(api, device):
  torch.manual_seed(253)
  ids = torch.tensor([[1, 0, 5, 7, 8], [4, 3, 2, 1, 0], [0, 0, 0, 0, 3]], device=device).T.contiguous().T
  mask = torch.tensor([[0, 1, 1, 1, 1], [1, 1, 0, 1, 1], [1, 1, 1, 1, 0]], device=device)
  labels = torch.tensor([[-1, 9, 0, -100, 3], [-1, 5, -3, 9, 7], [-1, 0, 0, 0, 9]], device=device)
  rows = [dict(input_ids=ids, labels=labels, attention_mask=mask, offset=0.25),
    dict(input_ids=ids[2:, :2], offset=0.0)]
  saved = deepcopy(rows)
  for dtype in (torch.float64, torch.float32, torch.float16, torch.bfloat16):
    if device == "cuda" and dtype == torch.bfloat16 and not torch.cuda.is_bf16_supported():
      continue
    model = Probe(device, dtype)
    params = deepcopy(model.state_dict())
    gradient = model.table.weight.grad.clone()
    expected = []
    for batch in rows:
      x = batch["input_ids"]
      y = batch.get("labels", x)
      valid = batch.get("attention_mask", torch.ones_like(x))
      for i in range(len(x)):
        positions = [j for j in range(x.size(1) - 1) if valid[i, j] and valid[i, j + 1] and y[i, j + 1] != -100]
        scores = params["table.weight"][x[i, positions]] + batch["offset"]
        expected.append(row_result(len(expected) + 1, scores, y[i, [j + 1 for j in positions]]))
    assert expected[2]["exact"] and expected[-1]["exact"]
    before = generators()
    seen = []

    def capture(results):
      assert type(results) is list and all(type(record) is dict for record in results)
      seen.append(deepcopy(results))
      results[0]["correct_tokens"] = 900
      results.clear()
      return False

    report = api.score_completions(model, iter(rows), capture, 3)
    assert list(map(len, seen)) == [3, 1] and model.widths == [3, 3, 1, 1]
    expected_rows = seen[0] + seen[1]
    verify(expected_rows, report, expected, 2, tolerance=1e-12 if dtype == torch.float64 else 2e-6)
    exact(api.score_completions(model, rows), report)
    exact(api.score_completions(model, rows, on_batch=None), report)
    exact(generators(), before)
    exact(model.state_dict(), params)
    exact(model.table.weight.grad, gradient)
    exact(rows, saved)
    assert model.training and not model.table.training

  failure = LookupError("callback interrupted")

  def fail(records):
    torch.rand(2, device=device)
    raise failure

  def broken():
    yield rows[0]
    raise LookupError("loader interrupted")

  def unread():
    raise AssertionError("read before validating options")
    yield

  def score(data, **options):
    return api.score_completions(model, data, **options)

  for size in (0, -1):
    reject(ValueError, "positive", lambda: score(unread(), loss_chunk_size=size))
  reject(ValueError, "on_batch", lambda: score(unread(), on_batch=9))
  reject(ValueError, "at least one completion", lambda: score(iter([])))
  pending = iter(rows)
  try:
    score(pending, on_batch=fail)
  except LookupError as error:
    assert error is failure
    failure.__traceback__ = None
  else:
    raise AssertionError("missing completion callback exception")
  assert next(pending) is rows[1] and next(pending, None) is None
  reject(LookupError, "loader interrupted", lambda: score(broken()))
  invalid = deepcopy(rows)
  invalid[0]["labels"][0].fill_(-100)
  reject(ValueError, "each row", lambda: score(invalid))
  invalid[0]["labels"][0, -1] = 9
  reject(ValueError, "outside", lambda: score(invalid))
  for bad in [float("nan"), float("inf")]:
    with patch.object(model, "project", side_effect=lambda h: h * bad):
      reject(ValueError, "nonfinite", lambda: score(rows))
  exact(generators(), before)
  exact(model.table.weight.grad, gradient)
  assert model.training and not model.table.training and torch.is_grad_enabled()
  print(device, "per-row scores, masking, ties, mixed dtypes, interruptions, gradients and RNG passed")


@torch.no_grad()
def check_scores(command, options, checkpoint, source, items, model, device, native=False,
    verified=False, batch=3, chunk=4):
  expected = []
  for prompt, answer in items:
    ids = torch.tensor([prompt + answer], device=device)
    result = model(ids, None)
    logits = getattr(result, "logits", result)
    scores = logits[0, len(prompt) - 1:-1]
    expected.append(row_result(len(expected) + 1, scores, ids[0, len(prompt):]))
  output = source.with_suffix(".scores.jsonl")
  settings = dict(options, GOO_BATCH_SIZE=str(batch), GOO_LOSS_CHUNK_SIZE=str(chunk))
  args = ["score_pairs", checkpoint, source, output]
  files = [f for f in (checkpoint, source) if f.is_file()]
  saved = [f.read_bytes() for f in files]
  before = generators()
  contents = None
  for compiled in ([False, True] if native else [False]):
    with patch.object(torch.optim.AdamW, "__init__", side_effect=AssertionError("unexpected optimizer")):
      with torch.autocast(device, dtype=torch.bfloat16, enabled=device == "cpu"):
        lines = command(settings, args, native=compiled)
    assert len(lines) == 1, lines
    report = json.loads(lines[0])
    assert report.pop("tokenizer_verified") is verified
    records = [json.loads(line) for line in output.read_bytes().splitlines()]
    assert output.stat().st_mode & 0o777 == 0o600 and output.read_bytes().endswith(b"\n")
    verify(records, report, expected, math.ceil(len(items) / batch), tolerance=2e-5)
    assert saved == [f.read_bytes() for f in files]
    exact(generators(), before)
    if contents is not None:
      exact((lines, records), contents)
    contents = (lines, records)
  return report


def failures(command, model, source):
  folder = source.parent
  output = folder / "protected.jsonl"
  output.write_bytes(b"previous scores")
  alias = folder / "alias.jsonl"
  alias.hardlink_to(source)
  original = source.read_bytes()

  def reject_file(text, options=None, out=output, path=model, records=source):
    before = {f: f.read_bytes() for f in folder.iterdir() if f.is_file()}
    rng = generators()
    command(options or {}, ["score_pairs", path, records, out], error=text)
    assert {f: f.read_bytes() for f in folder.iterdir() if f.is_file()} == before
    exact(generators(), rng)

  command({}, ["score_pairs", model, source], error="expected score_pairs")
  for name in [alias, source, model]:
    reject_file("keep model, input and output separate", out=name)
  reject_file("separate", records=model)
  reject_file("GOO_LOSS_CHUNK_SIZE", dict(GOO_LOSS_CHUNK_SIZE="0"))
  reject_file("GOO_BATCH_SIZE", dict(GOO_BATCH_SIZE="0"))
  reject_file("missing field", dict(GOO_PROMPT_FIELD="other"))
  source.write_bytes(original + b"\n{}")
  reject_file("line 8 missing field")
  source.write_bytes(original)
  broken = folder / "wrong_model.pt"
  state = torch.load(model, weights_only=True)
  state["settings"].pop("token_format")
  torch.save(state, broken)
  reject_file("packed checkpoint", path=broken)
  broken.write_bytes(b"unreadable")
  reject_file("could not score completions", path=broken)
  with patch.object(Path, "replace", side_effect=OSError("publication failed")):
    reject_file("publication failed")
  original_write = json.dumps
  count = 0

  def interrupt(value, *args, **kwargs):
    nonlocal count
    if isinstance(value, dict) and "log_probability" in value:
      count += 1
      if count == 4:
        raise OSError("late output interruption")
    return original_write(value, *args, **kwargs)

  with patch.object(json, "dumps", interrupt):
    reject_file("late output interruption", dict(GOO_BATCH_SIZE="2"))
  assert count == 4 and not any(p.is_dir() for p in folder.iterdir())
  print("protected scoring files, invalid checkpoints, late validation and interrupted output passed")
