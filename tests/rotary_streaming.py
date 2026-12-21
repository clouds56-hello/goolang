"""Use ordinary in-memory windows to check the bounded rotary trainer."""

import builtins
from collections.abc import Sequence
from hashlib import sha256
import json
import os
from pathlib import Path
from struct import iter_unpack
from unittest.mock import patch

import torch
from torch.utils.data import DataLoader

from transformer_reference import exact


def encoding(path):
  return {".u16le": "u16le", ".u32le": "u32le"}.get(path.suffix, "text")


def read_ids(path):
  data = path.read_bytes()
  unit = encoding(path)
  if unit == "text":
    return data
  code = "<H" if unit == "u16le" else "<I"
  return [value for value, in iter_unpack(code, data)]


def write_manifest(path, entries):
  rows = []
  for part in entries:
    row = {"path": os.path.relpath(part, path.parent)}
    if encoding(part) != "text":
      row["format"] = encoding(part)
    rows.append(row)
  path.write_text(json.dumps(rows))
  return path


def raw(path, size, start):
  path.write_bytes(bytes((start + 37 * i) % 256 for i in range(size)))
  return path


def fingerprint(parts):
  result = sha256()
  for path in parts:
    data = path.read_bytes()
    if encoding(path) != "text":
      result.update(b"2 " if encoding(path) == "u16le" else b"4 ")
    result.update(f"{len(data)} {sha256(data).hexdigest()}\n".encode("ascii"))
  return result.hexdigest()


class Stream:
  def __init__(self, train, held_out, shuffle=False, group=2, vocab=256):
    self.vocab = vocab
    self.train, self.held_out = train, held_out
    self.group = group if shuffle else 1
    self.options = dict(GOO_SAMPLER="shuffle" if shuffle else "stream")
    if shuffle:
      self.options["GOO_SHUFFLE_BATCHES"] = str(group)
    for key, parts in [("GOO_CORPUS_FORMAT", train), ("GOO_EVAL_FORMAT", held_out)]:
      if len(parts) > 1:
        self.options[key] = "shards"
      elif encoding(parts[0]) != "text":
        self.options[key] = encoding(parts[0])
    if encoding(train[0]) != "text":
      self.options["GOO_VOCAB_SIZE"] = str(vocab)
    self.description = f"{self.options['GOO_SAMPLER']} {len(train)}+{len(held_out)} files, vocab {vocab}"

  def paths(self, folder):
    def source(name, paths):
      return paths[0] if len(paths) == 1 else write_manifest(folder / name, paths)

    return source("train.json", self.train), source("valid.json", self.held_out)

  def batches(self, epoch, fitting, collate):
    rows = []
    for path in self.train if fitting else self.held_out:
      data = read_ids(path)
      for start in range(0, len(data) - 1, 9):
        rows.append(torch.tensor(list(data[start:start + 10])))
    if fitting and self.options["GOO_SAMPLER"] == "shuffle":
      width = 3 * self.group
      groups = [rows[i:i + width] for i in range(0, len(rows), width)]
      rows = []
      for i, group in enumerate(groups):
        seed = (901 + (epoch - 1) * len(groups) + i) % 2**63
        rng = torch.Generator().manual_seed(seed)
        rows.extend(group[j] for j in torch.randperm(len(group), generator=rng).tolist())
    return DataLoader(rows, batch_size=3, collate_fn=collate)

  def verify(self, state):
    settings = state["settings"]
    assert settings["config"]["vocab_size"] == self.vocab
    if "GOO_VOCAB_SIZE" in self.options:
      assert settings["token_format"] == "packed"
    else:
      assert "token_format" not in settings
    assert settings["train_sha256"] == fingerprint(self.train)
    assert settings["held_out_sha256"] == fingerprint(self.held_out)
    exact(settings["stream"], dict(version=1, sampler=self.options["GOO_SAMPLER"],
      train_format=self.options.get("GOO_CORPUS_FORMAT", "text"),
      eval_format=self.options.get("GOO_EVAL_FORMAT", "text"), shuffle_batches=self.group))
    for key, files in [("training", self.train), ("validation", self.held_out)]:
      assert state[key]["tokens"] == sum(len(read_ids(p)) - 1 for p in files)

  def relocate(self, moved):
    if len(self.train) == 1:
      moved.write_bytes(self.train[0].read_bytes())
      return
    # A repeated path may be replaced by two distinct copies with the same bytes.
    parts = []
    for i, part in enumerate(self.train):
      target = moved.with_name(f"relocated_{i}{part.suffix}")
      target.write_bytes(part.read_bytes())
      parts.append(target)
    write_manifest(moved, parts)


def check_streams(folder, run, compare, device, native):
  train = [raw(folder / f"part{i}", n, 11 + i) for i, n in enumerate([2, 47, 49])]
  train.append(train[0])
  valid = [raw(folder / f"held{i}", n, 200 + i) for i, n in enumerate([19, 24])]
  shuffled = Stream(train, valid, True, group=3)
  paths = shuffled.paths(folder)
  compare(folder, *paths, False, shuffled)
  compare(folder, *paths, False, shuffled, compact=True)
  if device == "cpu" or torch.cuda.is_bf16_supported():
    compare(folder, *paths, True, shuffled)
  ordered = Stream(train, valid)
  compare(folder, *paths, False, ordered)
  if device != "cpu":
    return
  for shuffle in [False, True]:
    single = Stream([folder / "train.raw"], [folder / "valid.raw"], shuffle, group=1)
    compare(folder, *single.paths(folder), False, single, cross=False)
  boundaries(folder, run, shuffled)
  failures(folder, run, shuffled, native)


def boundaries(folder, run, stream):
  # One target per window, a final single row, and a group seed wrapping to zero.
  path = raw(folder / "bytes", 14, 237)
  target = folder / "short_steps.pt"
  valid = write_manifest(folder / "parts.json", stream.held_out)
  settings = dict(GOO_SAVE_STATE=str(target), GOO_SAMPLER="shuffle",
    GOO_EVAL_FORMAT="shards", GOO_SEED=str(2**63 - 1), GOO_CONTEXT="1",
    GOO_SHUFFLE_BATCHES="2", GOO_MAX_GRAD_NORM="0", GOO_ACCUMULATE="33")
  order = []
  permute = torch.randperm
  iterate = DataLoader.__iter__
  sizes = set()

  def track(count, generator):
    order.append((count, generator.initial_seed()))
    return permute(count, generator=generator)

  def batches(loader):
    collate = loader.collate_fn

    def checked(indices):
      reads = []

      class Indices(Sequence):
        def __getitem__(self, key):
          reads.append(key)
          return indices[key]

        def __len__(self):
          reads.append("len")
          return len(indices)

        def __iter__(self):
          raise AssertionError("the collator should only read the start and size")

      batch = collate(Indices())
      assert reads == [0, "len"], reads
      sizes.add(len(indices))
      return batch

    with patch.object(loader, "collate_fn", checked):
      yield from iterate(loader)

  with patch.object(torch, "randperm", track), patch.object(DataLoader, "__iter__", batches):
    run(settings, path, valid)
  assert sizes == {1, 2, 3}, sizes
  assert order == [(6, 2**63 - 1), (6, 0), (1, 1), (6, 2), (6, 3), (1, 4)]
  state = torch.load(target, weights_only=True)
  assert state["updates"] == 2 and state["training"]["tokens"] == 13
  assert state["validation"]["tokens"] == 41

  # For a one-row dataset the two orders must give identical gradients.
  first = raw(folder / "first", 2, 31)
  for sampler in ["random", "stream", "shuffle"]:
    run(dict(GOO_SAMPLER=sampler, GOO_SAVE_STATE=str(target)), first, path)
    state = torch.load(target, weights_only=True)
    fields = {key: state[key] for key in ["model", "optimizer", "training", "validation"]}
    if sampler == "random":
      baseline = fields
    else:
      exact(fields, baseline)
  print("wrapping group seeds, one-byte targets and one-row sampler equivalence passed")


def failures(folder, run, stream, native):
  train, valid = stream.paths(folder)
  target = folder / "protected_stream.pt"
  options = dict(stream.options, GOO_SAVE_STATE=str(target), GOO_EPOCHS="1")
  run(options, train, valid)
  previous = target.read_bytes()
  resume = dict(options, GOO_RESUME=str(target), GOO_EPOCHS="2")
  changed = "checkpoint settings or input contents changed"
  for key, value, reason in [
    ("GOO_SAMPLER", "random", "shards require"), ("GOO_SAMPLER", "disk", "GOO_SAMPLER"),
    ("GOO_CORPUS_FORMAT", "u8", "GOO_CORPUS_FORMAT"),
    ("GOO_EVAL_FORMAT", "jsonl", "GOO_EVAL_FORMAT"),
    ("GOO_SHUFFLE_BATCHES", "0", "GOO_SHUFFLE_BATCHES"),
    ("GOO_SHUFFLE_BATCHES", "4097", "GOO_SHUFFLE_BATCHES"),
    ("GOO_SAMPLER", "stream", changed), ("GOO_SHUFFLE_BATCHES", str(stream.group + 1), changed),
  ]:
    run({**resume, key: value}, train, valid, error=reason)
  bad = folder / "invalid.json"
  for data, reason in [
    ([], "at least one shard"), ([{"path": "part0", "extra": 2}], "unknown key"),
    ([{"path": "part0", "format": "u16le"}], "at least two token IDs"),
    ([{"path": "part0", "format": "jsonl"}], "expected text"),
    ([{"path": "invalid.json"}], "manifests separate"),
    ([{"path": "valid.json"}], "manifests separate"),
    ([{"path": "missing"}], "expected a shard file"),
    ([{"path": "protected_stream.pt"}], "checkpoints separate"),
  ]:
    bad.write_text(json.dumps(data))
    run(resume, bad, valid, error=reason)

  for n in 0, 1:
    write_manifest(bad, [stream.train[0], raw(folder / "short.raw", n, 11)])
    run(resume, bad, valid, error="at least two bytes")
  hard, sym = folder / "hard", folder / "soft"
  hard.hardlink_to(stream.train[2])
  sym.symlink_to(stream.held_out[0])
  run(resume, train, write_manifest(bad, [hard]), error="separate training and validation")
  run(resume, write_manifest(bad, [sym]), valid, error="separate training and validation")
  for key in "GOO_RESUME", "GOO_SAVE_STATE":
    for alias in hard, sym:
      run({**resume, key: str(alias)}, train, valid, error="checkpoints separate")
  for parts in [stream.train[1:], stream.train + stream.train[:1], stream.train[::-1]]:
    run(resume, write_manifest(bad, parts), valid, error=changed)
  write_manifest(bad, stream.held_out[::-1])
  run(resume, train, bad, native=native, error=changed)
  # Changing a boundary must fail even if the concatenated bytes are unchanged.
  combined = folder / "combined.raw"
  combined.write_bytes(b"".join(p.read_bytes() for p in stream.train))
  run(resume, write_manifest(bad, [combined]), valid, error=changed)
  for part in stream.train[1], stream.held_out[1]:
    data, stamp = part.read_bytes(), part.stat()
    part.write_bytes(data[1:] + data[:1])
    os.utime(part, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
    run(resume, train, valid, error=changed)
    part.write_bytes(data)
  read_errors(run, resume, train, valid, stream.train[1])
  assert target.read_bytes() == previous
  run(resume, train, valid)
  assert torch.load(target, weights_only=True)["epoch"] == 2
  print("shard order, repetition, aliases, boundaries, input changes and read failures passed")


def read_errors(run, resume, train, valid, part):
  opening = builtins.open
  data = part.read_bytes()
  for test, message in [("empty", "short read while checking"), ("short", "short read from"),
    ("edit", "input changed"), ("replace", "input changed")]:
    calls = 0

    def intercept(path, *args, **kwargs):
      nonlocal calls
      if path != str(part):
        return opening(path, *args, **kwargs)
      calls += 1
      if test == "replace" and calls == 2:
        other = part.with_suffix(".new")
        other.write_bytes(data)
        other.replace(part)
      file = opening(path, *args, **kwargs)
      readinto = file.readinto

      def changed(buffer):
        n = readinto(buffer)
        if test == "edit":
          part.write_bytes(data[::-1])
        return n - 1 if test == "short" else n

      if test == "empty":
        file.read = lambda size: b""
      file.readinto = changed
      return file

    with patch.object(builtins, "open", intercept):
      if test == "empty":
        run(resume, train, valid, error=message)
      else:
        try:
          run(resume, train, valid)
        except ValueError as exc:
          assert message in str(exc), exc
        else:
          raise AssertionError(test)
    assert calls == (1 if test == "empty" else 2)
    part.write_bytes(data)
