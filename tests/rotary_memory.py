"""Measure the first two updates with a sparse byte file on Linux."""

import argparse
import builtins
import os
from pathlib import Path
import resource
import runpy
import sys
from tempfile import TemporaryDirectory
from time import perf_counter
from unittest.mock import patch

import torch
from torch.utils.data import DataLoader


def measure(program, folder, size, resume):
  train = folder / "train.raw"
  valid = folder / "held_out.raw"
  with train.open("wb") as file:
    file.truncate(size)
  assert train.stat().st_blocks == 0
  valid.write_bytes(bytes(range(256)))
  hashed = reads = 0
  windows, permutations, buffers = [], [], []
  open_file = builtins.open
  randperm, zeros = torch.randperm, torch.zeros
  iterate = DataLoader.__iter__
  update = torch.optim.AdamW.step
  steps = 0

  def trace_open(name, *args, **options):
    file = open_file(name, *args, **options)
    if name != str(train):
      return file
    read, readinto = file.read, file.readinto

    def digest(count):
      nonlocal hashed, reads
      assert 0 < count <= 1024 ** 2
      value = read(count)
      hashed += len(value)
      reads += 1
      # Drop scanned sparse pages in chunks to bound filesystem cache use.
      page = 16 * 1024 ** 2
      if file.tell() % page == 0:
        os.posix_fadvise(file.fileno(), file.tell() - page, page, os.POSIX_FADV_DONTNEED)
      return value

    def data(buffer):
      windows.append((file.tell(), len(buffer)))
      return readinto(buffer)

    file.read, file.readinto = digest, data
    return file

  def trace_buffers(*args, **options):
    if options.get("dtype") == torch.uint8:
      buffers.append(tuple(args[0]))
    return zeros(*args, **options)

  def permute(count, **options):
    permutations.append(count)
    return randperm(count, **options)

  def batches(loader):
    assert type(loader.dataset) is range
    yield from iterate(loader)

  def after(optimizer, *args, **options):
    nonlocal steps
    result = update(optimizer, *args, **options)
    steps += 1
    return result

  settings = {key: value for key, value in os.environ.items() if not key.startswith("GOO_")}
  settings.update(GOO_SAMPLER="shuffle", GOO_SHUFFLE_BATCHES="4", GOO_DEVICE="cpu",
    GOO_MAX_UPDATES="2")
  if resume:
    settings["GOO_SAVE_STATE"] = str(folder / "progress.pt")
  argv = [str(program), str(train), str(valid)]

  def execute():
    start = perf_counter()
    with patch.dict(os.environ, settings, clear=True), patch.object(sys, "argv", argv):
      with patch.object(builtins, "open", trace_open), patch.object(torch, "zeros", trace_buffers):
        with patch.object(torch, "randperm", permute), patch.object(DataLoader, "__iter__", batches):
          with patch.object(torch.optim.AdamW, "step", after):
            runpy.run_path(str(program), run_name="__main__")
    rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    print(size, "bytes in", reads, "hash reads,", windows, "data reads,",
      buffers, "uint8 buffers,", f"updates={steps},", rss, "KiB peak RSS,",
      round(perf_counter() - start, 2), "seconds")

  execute()
  assert steps == 2 and hashed == size
  assert windows == [(0, 2049), (2048, 2049)], windows
  assert permutations == [32, 32], permutations
  assert buffers == [(4, 65), (32, 65), (32, 65)], buffers
  if resume:
    hashed = reads = steps = 0
    windows, permutations, buffers = [], [], []
    settings.update(GOO_RESUME=settings["GOO_SAVE_STATE"], GOO_MAX_UPDATES="3")
    execute()
    assert steps == 1 and hashed == size
    assert windows == [(2048, 2049), (4096, 2049)], windows
    assert buffers == [(32, 65), (32, 65)], buffers
    assert permutations == [32, 32, 32], permutations


if __name__ == "__main__":
  parser = argparse.ArgumentParser(description=__doc__)
  parser.add_argument("program", type=Path)
  parser.add_argument("mib", type=int)
  parser.add_argument("--resume", action="store_true", help="restore and take a third step")
  args = parser.parse_args()
  if not 1 <= args.mib <= 65536:
    parser.error("expected a size in MiB from 1 to 65536")
  with TemporaryDirectory(dir=args.program.parent) as directory:
    measure(args.program.resolve(), Path(directory).resolve(), args.mib * 1024 ** 2, args.resume)
