"""Check supervised examples against an independent unshifted-label collator."""

from functools import partial
from hashlib import sha256
import json
from struct import pack
import tempfile
from unittest.mock import patch

import torch
from torch.nn import functional
from torch.nn.utils import clip_grad_norm_
from torch.nn.utils.rnn import pad_sequence
from torch.utils.data import DataLoader

from rotary_adapter_training import control, snapshot, trace
from rotary_initial import load, make_bundle
from rotary_lora import learnable
from rotary_sampling import sample
from rotary_scoring import check_scores, failures as scoring_failures
from rotary_reference import Reference
from rotary_streaming import read_ids
from rotary_tokens import write
from transformer_reference import exact


def examples(size, offset=0):
  items = []
  for index in range(size):
    n = index + offset
    p, a = 1 + (n * 5) % 4, 1 + (n * 3) % 5
    left = [(n * 11 + i * 3) % 37 for i in range(p)]
    right = [(n * 7 + i * 5) % 37 for i in range(a)]
    items.append((left, right))
  return items


def write_pairs(path, items, names=("prompt", "completion")):
  with path.open("w", encoding="utf-8", newline="") as out:
    for i, (left, right) in enumerate(items):
      value = {names[0]: left, names[1]: right, "extra": {"index": i}}
      if i:
        out.write("\r\n" if i % 2 else "\n")
      out.write(json.dumps(value, ensure_ascii=False))
  return path


def digest(path, items):
  ids = sha256()
  for prompt, answer in items:
    ids.update(f"{len(prompt)} {len(answer)}\n".encode())
    values = prompt + answer
    ids.update(pack(f"<{len(values)}I", *values))
  return sha256(sha256(path.read_bytes()).digest() + ids.digest()).hexdigest()


def collate(rows, device):
  ids, labels, masks = [], [], []
  for prompt, answer in rows:
    ids.append(torch.tensor(prompt + answer))
    labels.append(torch.tensor([-100] * len(prompt) + answer))
    masks.append(torch.ones(len(prompt) + len(answer), dtype=torch.bool))
  return (pad_sequence(ids, batch_first=True).to(device),
    pad_sequence(masks, batch_first=True).to(device),
    pad_sequence(labels, batch_first=True, padding_value=-100).to(device))


class Pairs:
  def __init__(self, folder, device, shuffle, vocab=37, names=("prompt", "completion")):
    self.vocab, self.device, self.names = vocab, device, names
    self.training, self.validation = examples(14), examples(7, 30)
    self.train = [write_pairs(folder / "train.jsonl", self.training, names)]
    self.valid = write_pairs(folder / "valid.jsonl", self.validation, names)
    self.description = "shuffled pairs" if shuffle else "sequential pairs"
    self.options = dict(GOO_SAMPLER="shuffle" if shuffle else "stream", GOO_SHUFFLE_BATCHES="3",
      GOO_VOCAB_SIZE=str(vocab), GOO_CORPUS_FORMAT="pairs", GOO_EVAL_FORMAT="pairs")
    if names != ("prompt", "completion"):
      self.options.update(GOO_PROMPT_FIELD=names[0], GOO_COMPLETION_FIELD=names[1])

  def batches(self, epoch, fitting, _collate):
    rows = self.training if fitting else self.validation
    if fitting and self.options["GOO_SAMPLER"] == "shuffle":
      groups = [rows[i:i + 9] for i in range(0, len(rows), 9)]
      rows = []
      for i, group in enumerate(groups):
        seed = int(self.options.get("GOO_SEED", "901"))
        generator = torch.Generator().manual_seed(seed + (epoch - 1) * len(groups) + i)
        order = torch.randperm(len(group), generator=generator).tolist()
        rows.extend(group[j] for j in order)
    return DataLoader(rows, batch_size=3, collate_fn=lambda part: collate(part, self.device))

  def verify(self, state):
    settings = state["settings"]
    assert settings["config"]["vocab_size"] == self.vocab and settings["token_format"] == "packed"
    exact(settings["pairs"], dict(version=1, prompt=self.names[0], completion=self.names[1]))
    assert settings["train_sha256"] == digest(self.train[0], self.training)
    assert settings["held_out_sha256"] == digest(self.valid, self.validation)
    for key, items in [("training", self.training), ("validation", self.validation)]:
      assert state[key]["tokens"] == sum(len(a) for _, a in items)
      assert state[key]["rows"] == len(items)

  def relocate(self, moved):
    moved.write_bytes(self.train[0].read_bytes())


def adapters(folder, command, api, device, native, selected=False):
  folder.mkdir()
  data = Pairs(folder, device, True)
  paths = [data.train[0], data.valid]
  initial = folder / "base.pt"
  saved = folder / "trained.pt"
  source = make_bundle(api, initial, torch.float32, False)
  options = dict(data.options, GOO_INIT_LLAMA=str(initial), GOO_CONTEXT="9", GOO_SEED="41",
    GOO_BATCH_SIZE="3", GOO_ACCUMULATE="2", GOO_LEARNING_RATE="0.0006", GOO_EPOCHS="2",
    GOO_LOSS_CHUNK_SIZE="3", GOO_MAX_GRAD_NORM="0.25", GOO_SAVE_STATE=str(saved))
  if selected:
    options["GOO_PROJECT_TARGETS_ONLY"] = "1"
  data.options["GOO_SEED"] = "41"
  model = control(source, ["q_proj", "v_proj"], 3, 3.0, device)
  optimizer = torch.optim.AdamW(learnable(model), lr=0.0006)
  updates = []
  for epoch in [1, 2]:
    batches = list(data.batches(epoch, True, None))
    for start in range(0, len(batches), 2):
      optimizer.zero_grad(set_to_none=True)
      count = 0
      for ids, mask, labels in batches[start:start + 2]:
        scores = model(ids, mask)[:, :-1].flatten(0, 1)
        targets = labels[:, 1:].flatten()
        functional.cross_entropy(scores, targets, reduction="sum").backward()
        count += int((targets != -100).sum())
      for parameter in learnable(model):
        parameter.grad.div_(count)
      clip_grad_norm_(learnable(model), 0.25)
      optimizer.step()
      updates.append(snapshot(optimizer))

  _, actual, stages = trace(command, dict(options, GOO_LORA_RANK="3"), paths)
  assert len(actual) == len(stages) == len(updates) == 6
  torch.testing.assert_close(actual, updates, atol=2e-5, rtol=1e-5)
  final = load(saved)
  data.verify(final)
  assert "model" not in final and final["settings"]["loss_chunk_size"] == 3
  assert final["settings"].get("project_targets_only") is (True if selected else None)
  if device == "cpu":
    mismatch = dict(options, GOO_PROJECT_TARGETS_ONLY=str(int(not selected)), GOO_RESUME=str(saved))
    command(mismatch, paths, error="settings or input contents changed")
    exact(load(saved), final)
  factors = {k: p.detach().cpu() for k, p in model.named_parameters() if p.requires_grad}
  torch.testing.assert_close(final["adapter"]["factors"], factors, atol=2e-5, rtol=1e-5)
  for i, stage in enumerate(stages[:-1]):
    torch.save(stage, saved)
    command(dict(options, GOO_RESUME=str(saved)), paths, native=native and i == 1)
    exact(load(saved), final)

  start = [0, 4, 9]
  prompt = write(folder / "prompt.u16le", start)
  output = folder / "reply.u16le"
  expected = sample(model.eval(), torch.tensor([start], device=device), None, 10, 11)[0].tolist()
  command(dict(options, GOO_NEW_TOKENS="11"), ["generate_ids", "u16le", saved, prompt, output])
  assert read_ids(output) == expected
  if selected:
    check_scores(command, options, saved, data.valid, data.validation, model, device, native, chunk=3)
    command({}, ["score_pairs", saved, data.valid, output], error="require GOO_INIT_LLAMA")
    command(options, ["score_pairs", saved, data.valid, initial], error="keep initial weights separate")
  print(device, "adapters, selected", selected, "length-3 loss chunks, every restart and eleven IDs matched")


def selected_dense(folder, command, device, native):
  folder.mkdir()
  data = Pairs(folder, device, True)
  saved = folder / "selected.pt"
  options = dict(data.options, GOO_PROJECT_TARGETS_ONLY="1", GOO_LOSS_CHUNK_SIZE="4",
    GOO_COMPACT_ATTENTION="1", GOO_TIE_EMBEDDINGS="1", GOO_CHECKPOINT_BLOCKS="1",
    GOO_PRECISION="bf16" if device == "cpu" or torch.cuda.is_bf16_supported() else "fp32",
    GOO_SAVE_STATE=str(saved))
  paths = [data.train[0], data.valid]
  expected = []
  possible = 0
  for epoch, fitting in [(0, False), (1, True), (1, False), (2, True), (2, False)]:
    for ids, mask, labels in data.batches(epoch, fitting, None):
      targets = labels[:, 1:]
      possible += targets.numel()
      expected.extend(targets[targets != -100].split(4))

  projected = []
  original = functional.cross_entropy

  def record(scores, targets, **kwargs):
    assert scores.shape == (len(targets), data.vocab) and scores.dtype == torch.float32
    projected.append(targets.detach().clone())
    return original(scores, targets, **kwargs)

  with patch.object(functional, "cross_entropy", record):
    _, steps, stages = trace(command, options, paths)
  exact(projected, expected)
  final = load(saved)
  data.verify(final)
  assert len(stages) == len(steps) == 6 and final["settings"]["project_targets_only"] is True
  for step, stage in enumerate(stages[:-1]):
    torch.save(stage, saved)
    command(dict(options, GOO_RESUME=str(saved)), paths, native=native and step == 0)
    exact(load(saved), final)
  for index, stage in enumerate([stages[0], final]):
    torch.save(stage, saved)
    model = Reference(**stage["settings"]["config"]).to(device).eval()
    model.load_state_dict(stage["model"])
    check_scores(command, {}, saved, data.valid, data.validation, model, device, native and not index,
      batch=1 if index else 4, chunk=128 if index else 1)
  if device == "cpu":
    scoring_failures(command, saved, data.valid)
  used = sum(map(len, projected))
  assert used < possible
  print(device, used, "of", possible, "positions projected, shared weights and every restart matched")


def failures(folder, command, native):
  folder.mkdir()
  data = Pairs(folder, "cpu", True)
  train = data.train[0]
  paths = [train, data.valid]
  valid = data.valid.read_bytes()
  saved = folder / "partial.pt"
  options = dict(data.options, GOO_MAX_UPDATES="1", GOO_SAVE_STATE=str(saved))
  temporary = tempfile.TemporaryFile
  files = []
  fault = None

  def track(*args, **kwargs):
    if fault == "open" and files:
      raise OSError("out of temporary space")
    result = temporary(*args, **kwargs)
    if fault == "write":
      result.write = lambda _: 0
    files.append(result)
    return result

  with patch.object(tempfile, "TemporaryFile", track):
    command(options, paths)
  assert len(files) >= 2 and all(f.closed for f in files)
  original = saved.read_bytes()
  partial_state = load(saved)
  assert 6 == partial_state["partial"]["rows"]

  def reject(error, settings=options, compiled=False, line=None, failed_path=data.valid):
    files.clear()
    with patch.object(tempfile, "TemporaryFile", track):
      with patch.object(torch.optim.AdamW, "step", side_effect=AssertionError("unexpected step")):
        report = command(settings, paths, error=error, native=compiled)
        if line is not None:
          assert any(f"{failed_path} line {line} " in entry and error in entry for entry in report), report
    assert all(f.closed for f in files) and saved.read_bytes() == original

  fault = "open"
  reject("out of temporary space")
  fault = "write"
  reject("short write", line=1, failed_path=train)
  fault = None
  for row, error in [
    (b"\n", "invalid JSON"),
    (b"{", "invalid JSON"),
    (b"\xff", "utf-8"),
    (b"{}", "missing field prompt"),
    (b'{"prompt":[3]}', "missing field completion"),
    (b'{"prompt":"x","completion":"y"}', "require GOO_TOKENIZER"),
    (b'{"prompt":[],"completion":[1]}', "empty prompt or completion"),
    (b'{"prompt":[0],"completion":[]}', "empty prompt or completion"),
    (b'{"prompt":"x","completion":[1]}', "two strings or two arrays"),
    (b'{"prompt":[true],"completion":[0]}', "integer token IDs"),
    (b'{"prompt":[1],"completion":[1.0]}', "integer token IDs"),
    (b'{"prompt":[-1],"completion":[0]}', "outside model vocabulary"),
    (b'{"prompt":[0],"completion":[37]}', "outside model vocabulary"),
    (b'{"prompt":[0,1,2,3,4,5,6,7],"completion":[8,9,10]}', "exceeds GOO_CONTEXT"),
  ]:
    data.valid.write_bytes(valid + b"\n" + row)
    reject(error, line=8)
  data.valid.write_bytes(b"")
  reject("nonempty JSON Lines")
  data.valid.write_bytes(b'{"prompt":[1],"completion":[2]}\n' * 2100 + b"{}")
  reject("line 2101 missing field")
  if native:
    reject("line 2101 missing field", compiled=True)
  data.valid.write_bytes(valid)
  reject("GOO_PROJECT_TARGETS_ONLY must be 0 or 1", dict(options, GOO_PROJECT_TARGETS_ONLY="true"))
  reject("positive GOO_LOSS_CHUNK_SIZE", dict(options, GOO_PROJECT_TARGETS_ONLY="1"))
  reject("pairs require", dict(options, GOO_SAMPLER="random"))
  reject("both training and validation", dict(options, GOO_CORPUS_FORMAT="text"))
  reject("distinct nonempty", dict(options, GOO_PROMPT_FIELD="completion"))
  reject("distinct nonempty", dict(options, GOO_COMPLETION_FIELD=""))
  resume = dict(options, GOO_RESUME=str(saved))
  data.valid.write_bytes(valid + b"\n")
  reject("settings or input contents changed", resume)
  data.valid.write_bytes(valid)
  corrupted = folder / "bad.pt"
  partial_state["partial"]["tokens"] += 1
  torch.save(partial_state, corrupted)
  reject("invalid partial progress", dict(resume, GOO_RESUME=str(corrupted)))
  write_pairs(train, [([0, 1, 2, 3], [4, 5, 6, 7, 8, 9])])
  command(dict(options, GOO_SAVE_STATE=str(folder / "exact.pt")), paths)
  write_pairs(train, [([65536], [262143])])
  write_pairs(data.valid, [([65535], [65536])])
  command(dict(options, GOO_VOCAB_SIZE="262144", GOO_SAVE_STATE="", GOO_WIDTH="4", GOO_HEADS="1",
    GOO_LAYERS="1", GOO_FF_WIDTH="6", GOO_CONTEXT="1"), paths)
  print("validation, protected checkpoint, temporary cleanup, shuffled counts, wide IDs and exact limit passed")


def check_text_pairs(folder, command, compare, device, native):
  import sys
  from tokenizers import Tokenizer, models, processors

  folder.mkdir()
  vocab = {ch: i for i, ch in enumerate(["a", "b", "ab", " ", "猫", "🦀", "[start]", "[end]"])}
  codec = Tokenizer(models.BPE(vocab, [("a", "b")]))
  codec.add_special_tokens(["[start]", "[end]"])
  codec.post_processor = processors.TemplateProcessing(
    single="[start] $A [end]", special_tokens=[("[start]", 6), ("[end]", 7)])
  codec.enable_padding(length=9)
  codec.enable_truncation(max_length=3)
  path = folder / "tokenizer.json"
  codec.save(str(path))
  codec.no_padding()
  codec.no_truncation()

  records = [("a", "b"), ("🦀 ab", " 猫"), ("aab", "ab "), ("aa", "bab"),
    ("a ", "bbbba"), ("a", " 🦀"), ([0], [1, 5, 7])]
  def ids(part):
    return part if isinstance(part, list) else codec.encode(part, add_special_tokens=False).ids

  assert ids("a") + ids("b") == [0, 1] and ids("ab") == [2]
  expected = [(ids(p), ids(a)) for p, a in records]
  data = Pairs(folder, device, True, len(vocab), ("query", "response"))
  data.training, data.validation = expected * 2, expected[::-1]
  write_pairs(data.train[0], records * 2, data.names)
  write_pairs(data.valid, records[::-1], data.names)
  del data.options["GOO_VOCAB_SIZE"]
  data.options.update(GOO_TOKENIZER=str(path), GOO_PYTHON=sys.executable)
  compare(folder, data.train[0], data.valid, False, data)
  trained = folder / "trained.pt"
  state = load(trained)
  assert state["settings"]["tokenizer_sha256"] == sha256(path.read_bytes()).hexdigest()

  prompt = folder / "prompt.txt"
  prompt.write_text("a")
  model = Reference(**state["settings"]["config"]).to(device).eval()
  model.load_state_dict(state["model"])
  result = sample(model, torch.tensor([[0]], device=device), None, 10, 10)[0].tolist()
  answer = folder / "answer.txt"
  settings = dict(data.options, GOO_NEW_TOKENS="10", GOO_ADD_SPECIAL_TOKENS="0")
  command(settings, ["generate_text", trained, prompt, answer], native=native)
  assert answer.read_bytes() == codec.decode(result).encode()

  check_scores(command, data.options, trained, data.valid, data.validation, model, device, native, verified=True)
  args = ["score_pairs", trained, data.valid, answer]
  command(dict(data.options, GOO_TOKENIZER=""), args, error="does not match")
  command(data.options, [*args[:-1], path], error="keep GOO_TOKENIZER separate")
  original = path.read_bytes()
  path.write_bytes(original + b" ")
  command(data.options, args, error="does not match")
  path.write_bytes(original)
  write_pairs(data.valid, [("unknown", "a")], data.names)
  command(data.options, [data.train[0], data.valid], error="empty prompt")
  print(device, "BPE prompt boundary, mixed rows, digest, completion metrics and decoded text matched")


def copy_task(folder, command, api, device):
  # Keep the prefix tags disjoint. The answer copies the key and emits
  # the stop ID, including when generation sees just the prompt.
  folder.mkdir()

  def rows(first, stop):
    return [([9 + tag, 33, key, 34], [key, 35]) for tag in range(first, stop) for key in range(1, 9)]

  test = rows(20, 24)
  train = write_pairs(folder / "train.jsonl", rows(0, 20))
  valid = write_pairs(folder / "valid.jsonl", test)
  saved = folder / "learned.pt"
  options = dict(GOO_EPOCHS="6", GOO_SEED="41", GOO_CORPUS_FORMAT="pairs", GOO_EVAL_FORMAT="pairs",
    GOO_SAMPLER="shuffle", GOO_SHUFFLE_BATCHES="4", GOO_BATCH_SIZE="16", GOO_ACCUMULATE="1",
    GOO_CONTEXT="8", GOO_VOCAB_SIZE="36", GOO_WIDTH="32", GOO_HEADS="4", GOO_FF_WIDTH="64",
    GOO_LAYERS="2", GOO_LEARNING_RATE="0.008", GOO_SAVE_STATE=str(saved))
  report = command(options, [train, valid], defaults=False)
  state = load(saved)
  model = api.make_decoder(**state["settings"]["config"])
  model.load_state_dict(state["model"])
  api.move_decoder(model, device)
  prompts = torch.tensor([p for p, _ in test], device=device)
  expected = torch.tensor([p + a for p, a in test], device=device)
  generated = api.generate(model, prompts, max_new_tokens=2, stop_id=35)
  assert torch.equal(generated, expected)
  assert state["updates"] == 60 and state["validation"]["tokens"] == 64
  reference = Reference(**state["settings"]["config"]).to(device).eval()
  reference.load_state_dict(state["model"])
  summary = check_scores(command, {}, saved, valid, test, reference, device, batch=7, chunk=5)
  assert summary["correct_rows"] == 32 and summary["correct_tokens"] == 64
  print(device, report[0], report[-1], "32/32 exact generated pairs and per-row scores")


def check_pairs(folder, command, compare, device, native, api):
  if device == "cpu":
    failures(folder / "failures", command, native)
  data = Pairs(folder, device, True)
  compare(folder, data.train[0], data.valid, False, data)
  if device == "cpu" or torch.cuda.is_bf16_supported():
    sequential = Pairs(folder, device, False, names=("question", "answer"))
    compare(folder, sequential.train[0], sequential.valid, True, sequential,
      cross=False, compact=True, replay=True, tied=True)
  adapters(folder / "adapters", partial(command, defaults=False), api, device, native)
  adapters(folder / "selected", partial(command, defaults=False), api, device, native, selected=True)
  selected_dense(folder / "dense", command, device, native)
  copy_task(folder / "copy", command, api, device)
