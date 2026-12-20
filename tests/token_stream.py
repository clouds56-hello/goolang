"""A file larger than a single input, three encoders and one exact restart."""

import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile

import torch

project = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(project / "tests"))
from transformer_reference import exact

compiler = Path(sys.argv[1]).resolve()
version = f"3.{sys.version_info.minor}"
env = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
env.update(GOO_PYTHON=sys.executable, GOO_JS="node", OMP_NUM_THREADS="1", MKL_NUM_THREADS="1",
  OPENBLAS_NUM_THREADS="1", GOO_DEVICE="cpu")


def run(*args, **settings):
  result = subprocess.run(args, cwd=root, env={**env, **settings}, capture_output=True, text=True)
  assert result.returncode == 0, (args, result.stdout, result.stderr)
  return result.stdout


def host(name, target):
  return [compiler, "run", project / "workloads" / name, "-t", target, "--python-version", version]


def encode(target, chunk, file):
  message = run(*host("prepare_tokens", target), "--", "encode", vocab, source, file, str(chunk))
  assert message.strip() == f"{len(data)} bytes, {len(expected) // 2} tokens"
  assert file.read_bytes() == expected
  print(target, chunk, message.strip(), flush=True)


def train(target, steps, resume=False):
  run(*host("byte_lm", target), GOO_CORPUS=str(corpus), GOO_CORPUS_FORMAT="u16le",
    GOO_VOCAB_SIZE="260", GOO_SAMPLER="shuffle", GOO_SHUFFLE_BATCHES="3", GOO_CONTEXT="7",
    GOO_BATCH_SIZE="5", GOO_CHUNK_CHARS="29", GOO_STEPS=str(steps), GOO_SAVE_STATE=str(state),
    GOO_RESUME=str(state) if resume else "", GOO_SEED="42")
  return torch.load(state, map_location="cpu", weights_only=True)


with tempfile.TemporaryDirectory() as tmp:
  root = Path(tmp)
  vocab = root / "merges.bpe"
  source = root / "input.bin"
  corpus = root / "train.bin"
  state = root / "run.pt"
  rules = [(97, 97), (256, 256), (98, 98), (256, 258)]
  vocab.write_bytes(b"GBPE\x01" + b"".join(struct.pack("<HH", *pair) for pair in rules))
  # No rule crosses the ff separator. The last three bytes need a final flush.
  repeats = 210213
  data = b"aaaaaabb\x00\xff" * repeats + b"aaa"
  expected = struct.pack("<4H", 257, 259, 0, 255) * repeats + struct.pack("<2H", 256, 97)
  assert len(data) > 2**21
  source.write_bytes(data)
  encode("wasm", 8191, corpus)
  direct = train("python", 7)
  assert direct["step"] == 7
  encode("python", 65536, root / "other.bin")
  corpus = root / "native.bin"
  encode("native", 262144, corpus)
  # The checkpoint checks file metadata. Keep this file stable across
  # the restart. The uninterrupted run used the Wasm encoder's output.
  # Keep the trainer's own read-ahead fixed to compare the full cursor,
  # including its unconsumed buffer and physical byte offset.
  partial = train("python", 2)
  assert partial["step"] == 2 and partial["cursor"]["pending"]["offset"] == 10
  resumed = train("native", 5, resume=True)
  for saved, path in [(direct, root / "train.bin"), (resumed, corpus)]:
    info = path.stat()
    assert saved["settings"].pop("corpus") == {
      "path": str(path), "size": len(expected), "modified_ns": info.st_mtime_ns,
    }
  exact(direct, resumed)
  print("seven updates matched all weights, optimizer, RNG and shuffled cursor", flush=True)
