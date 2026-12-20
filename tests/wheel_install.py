"""Install wheels in local environments and run existing Python clients."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


project = Path(__file__).resolve().parent.parent
compiler = Path(sys.argv[1]).resolve()
version = f"3.{sys.version_info.minor}"


def command(*args, cwd, fail=False, env=None):
  result = subprocess.run(args, cwd=cwd, env=env, text=True, capture_output=True)
  output = result.stdout + result.stderr
  assert (result.returncode != 0) == fail, (args, output)
  return output


def build(folder, package, target, *args, minor=version):
  folder.mkdir(parents=True)
  command(compiler, "wheel", package, "-t", target, "--out-dir", folder,
    "--python-version", minor, *args, cwd=folder)
  wheel, = folder.glob("*.whl")
  return wheel


def environment(root, system=False):
  options = ["--system-site-packages"] if system else []
  command(sys.executable, "-I", "-m", "venv", *options, root, cwd=root.parent)
  return root / "bin" / "python"


def install(python, *files, fail=False):
  return command(python, "-I", "-m", "pip", "--isolated", "--disable-pip-version-check",
    "--no-cache-dir", "install", "--no-index", *files, cwd=python.parent, fail=fail)


def check_basic(folder):
  with tempfile.TemporaryDirectory() as source:
    package = Path(source) / "numbers"
    shutil.copytree(project / "examples/numbers", package, ignore=shutil.ignore_patterns("build"))
    (package / "src/check.goo").write_text("""
use python::{PyObject, json};

type Record = dict<str, str>;

pub fn records(text: str) -> [Record] = json::loads;

pub fn lengths(row: Record) -> dict<str, i32> {
  {key: value.len() for (key, value) in row.items()}
}

pub fn counter() -> PyObject {
  PyObject::callback((rows: [Record]) => [lengths(row) for row in rows])
}

pub fn keyword_counter() -> PyObject {
  PyObject::named_callback((rows: [Record]) => [lengths(row) for row in rows])
}

#[python(raises)]
#[python(defaults)]
pub fn positive(n: int = 1n) -> Result<int, str> {
  if n > 0 { Result::Ok(n) } else { Result::Err("choose a positive number") }
}
""", encoding="utf-8")
    wheels = {target: build(folder / target, package, target)
      for target in ["python", "extension"]}
    tokenizer = Path(source) / "bpe"
    shutil.copytree(project / "packages/bpe", tokenizer, ignore=shutil.ignore_patterns("build"))
    bpe = {target: build(folder / ("bpe_" + target), tokenizer, target) for target in wheels}
    wrong = build(folder / "wrong", package, "python",
      minor="3.12" if version != "3.12" else "3.13")
    # Only the local helper mentions the external distribution.
    with (package / "Goo.toml").open("a", encoding="utf-8") as manifest:
      manifest.write('\n[dependencies]\nhelper = { path = "helper" }\n')
    (package / "src/client.goo").write_text("""
use helper::lib::answer;
pub fn dependency_answer() -> i32 { answer() }
""", encoding="utf-8")
    helper = package / "helper"
    (helper / "src").mkdir(parents=True)
    (helper / "src/lib.goo").write_text("""
use python::missing_goo_wheel_fixture as fixture;
pub fn answer() -> i32 { i32(fixture::answer()) }
""", encoding="utf-8")
    (helper / "Goo.toml").write_text("""
[package]
name = "helper"
version = "1.0"
[python]
name = "bundled_helper"
requires = ["missing-goo-wheel-fixture>=1.0"]
""", encoding="utf-8")
    missing = build(folder / "missing", package, "python", "--name", "missing_test")
    provider = Path(source) / "external"
    (provider / "src").mkdir(parents=True)
    (provider / "Goo.toml").write_text(
      '[package]\nname = "missing_goo_wheel_fixture"\nversion = "1.0"\n', encoding="utf-8")
    (provider / "src/lib.goo").write_text("pub fn answer() -> i32 { 42 }\n", encoding="utf-8")
    dependency = build(folder / "provider", provider, "python")

  # The same client runs in each fresh environment after deleting the sources.
  client = folder / "client.py"
  client.write_text("""
import goo_numbers as lib
import inspect
import numbers
from importlib.metadata import version
from pathlib import Path
import sys

assert str(inspect.signature(lib.gcd)) == "(a, b)"
assert lib.gcd(54, 24) == lib.gcd(b=24, a=54) == lib.gcd(54, b=24) == 6
assert lib.describe(97) == "97 is prime"
assert lib.SMALLEST_PRIME == 2
rows = lib.records('[{"prompt":"sky","completion":"blue"},{"text":"海"}]')
assert lib.lengths(rows[0]) == {"prompt": 3, "completion": 4}
count = lib.counter()
assert lib.keyword_counter()(rows=rows) == count(rows)
assert count(rows) == [{"prompt": 3, "completion": 4}, {"text": 1}]
try:
  count([{"text": 7}])
except TypeError:
  pass
else:
  raise AssertionError("integer record field")
assert list(count(rows)[0]) == ["prompt", "completion"]
assert lib.positive() == 1 and lib.positive(n=2) == 2
try:
  lib.positive(-1)
except ValueError as error:
  assert str(error) == "choose a positive number"
else:
  raise AssertionError("expected a checked error")
assert isinstance(lib.gcd(-7, 0), numbers.Integral)
assert version("goo-numbers") == "0.1.0"
assert Path(lib.__file__).is_relative_to(sys.prefix)
print(Path(lib.__file__).name)
""", encoding="utf-8")
  for target, wheel in wheels.items():
    python = environment(folder / (target + "_env"))
    install(python, wheel, bpe[target])
    check = command(python, "-I", project / "tests/bpe.py", "--installed", cwd=folder)
    assert "round trips passed" in check
    file = command(python, "-I", client, cwd=folder).strip()
    assert file == ("goo_numbers.pyc" if target == "python" else "goo_numbers.so")
    assert "supported wheel" in install(python, wrong, fail=True)
    assert "missing-goo-wheel-fixture" in install(python, missing, fail=True)
    install(python, missing, "--find-links", dependency.parent)
    command(python, "-I", "-c", """
import missing_test
from importlib.metadata import requires
assert requires("missing-test") == ["missing-goo-wheel-fixture>=1.0"]
assert missing_test.dependency_answer() == 42
""", cwd=folder)
    assert command(python, "-I", client, cwd=folder).strip() == file
    print(version, target, "client passed, incompatible wheel rejected, missing dependency recovered locally")


def check_installed_entry(python, folder):
  # Use only files from the client directory and the installed modules.
  (folder / "train.txt").write_text("Small independent training data.\n" * 2, encoding="utf-8")
  (folder / "held_out.txt").write_text("An independent test sentence.\n", encoding="utf-8")
  base = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
  base.update(GOO_CORPUS="train.txt", GOO_EVAL_CORPUS="held_out.txt", GOO_SAMPLER="shuffle",
    GOO_MODEL="kernel", GOO_OPTIMIZER="clipped_sgd", GOO_LOSS_LAYOUT="flat",
    GOO_LEARNING_RATE="0.04", GOO_WARMUP_STEPS="2", GOO_DECAY_END="5", GOO_MIN_LEARNING_RATE="0.004",
    GOO_BATCH_SIZE="7", GOO_CONTEXT="13", GOO_MICRO_BATCH_SIZE="3",
    GOO_LAYERS="2", GOO_WIDTH="48", GOO_HEADS="6", GOO_FF_WIDTH="81")

  def train(steps, **settings):
    env = {**base, "GOO_STEPS": str(steps), **settings}
    return command(python, "-I", "-m", "byte_lm", cwd=folder, env=env)

  first = train(3, GOO_SAVE_STATE="state.pt", GOO_BEST_STATE="selected.pt", GOO_EVAL_EVERY="2")
  assert "saved training state at step 3" in first and "saved best validation state at step 2" in first
  resumed = train(2, GOO_RESUME="state.pt", GOO_CHECKPOINT="resumed.pt", GOO_BEST_STATE="selected.pt")
  assert "restored best validation loss" in resumed
  direct = train(5, GOO_CHECKPOINT="direct.pt")
  assert "resuming training from step 3" in resumed
  assert "step 5  learning rate 0.004" in resumed
  assert "step 5  validation loss" in resumed

  def validation_report(output):
    return [line for line in output.splitlines() if line.startswith("step 5  validation loss ")]

  assert validation_report(resumed) == validation_report(direct)
  (folder / "train.txt").unlink()
  (folder / "held_out.txt").unlink()
  response = command(python, "-I", "-m", "byte_lm", "generate", "selected.pt", "Goo",
    cwd=folder, env={**base, "GOO_NEW_TOKENS": "3"})
  prediction = json.loads(response)
  assert prediction["ids"][:3] == list(b"Goo") and len(prediction["ids"]) == 6
  assert prediction["text"] == bytes(prediction["ids"]).decode("utf-8", "replace")
  print(command(python, "-I", "-c", """
import torch
selected = torch.load("selected.pt", weights_only=True)
assert selected["step"] == selected["best_validation"]["step"] in (2, 3, 5)
a, b = [torch.load(p, weights_only=True) for p in ("direct.pt", "resumed.pt")]
assert a and a.keys() == b.keys() and all(torch.equal(a[k], b[k]) for k in a)
print("installed trainer resumed with", len(a), "matching tensors")
""", cwd=folder).strip())


def check_saved_tokenizer(python, folder, train):
  # Build once with the installed entry point. Neither environment
  # has installed the optional standalone tokenizer wheel yet.
  if train:
    (folder / "codes.bpe").write_bytes(b"GBPE\x01a\x00b\x00")
    (folder / "codes.bin").write_bytes(b"\x00\x01 \x00c\x00" * 23)
    env = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
    env.update(GOO_CORPUS="codes.bin", GOO_CORPUS_FORMAT="u16le", GOO_BPE_VOCAB="codes.bpe",
      GOO_DEVICE="cpu", GOO_STEPS="3", GOO_CONTEXT="5", GOO_SAVE_STATE="codes.pt")
    command(python, "-I", "-m", "byte_lm", cwd=folder, env=env)
    (folder / "codes.bpe").unlink()
    (folder / "codes.bin").unlink()
    command(python, "-I", "-m", "byte_lm", "export_model", "codes.pt", "model.pt", cwd=folder, env=env)
    output = command(python, "-I", "-m", "byte_lm", "generate", "model.pt", "abab",
      cwd=folder, env={**env, "GOO_NEW_TOKENS": "2"})
    (folder / "codes.json").write_text(output, encoding="utf-8")
    examples = folder / "records.jsonl"
    examples.write_text('{"prompt":"ab","completion":"ab!"}\n' * 3, encoding="utf-8")
    validation = folder / "held.jsonl"
    validation.write_text('{"prompt":"abab","completion":"c!"}\n', encoding="utf-8")
    env.pop("GOO_SAVE_STATE")
    env["GOO_EVAL_RECORDS"] = validation.name
    report = command(python, "-I", "-m", "byte_lm", "fine_tune", "model.pt",
      examples.name, "answers.pt", cwd=folder, env={**env, "GOO_BATCH_SIZE": "2",
        "GOO_SELECT_EPOCH": "best", "GOO_EPOCHS": "2"})
    assert "epoch 1 updates 2 rows 3 tokens 6" in report
    adapter = command(python, "-I", "-m", "byte_lm", "fine_tune", "model.pt",
      examples.name, "merged.pt", cwd=folder, env={**env, "GOO_LORA_RANK": "2",
        "GOO_SELECT_EPOCH": "best", "GOO_EPOCHS": "2"})
    assert adapter.startswith("adapter rank 2 trainable parameters 384 ")
    winner = int(adapter.splitlines()[-1].removeprefix("selected epoch "))
    candidate = adapter.splitlines()[2 * winner].split(" validation ")[1]
    (folder / "merged.json").write_text(candidate, encoding="utf-8")
    compact = command(python, "-I", "-m", "byte_lm", "fine_tune", "model.pt",
      examples.name, "adapter.pt", cwd=folder, env={**env, "GOO_LORA_RANK": "2",
        "GOO_SELECT_EPOCH": "best", "GOO_EPOCHS": "2", "GOO_LORA_OUTPUT": "adapter"})
    assert compact == adapter
    command(python, "-I", "-m", "byte_lm", "merge_adapter", "model.pt",
      "adapter.pt", "rebuilt.pt", cwd=folder, env=env)
    examples.unlink()
    score = command(python, "-I", "-m", "byte_lm", "score_records", "answers.pt", validation.name,
      cwd=folder, env=env)
    scores = [json.loads(line.split(" validation ")[1]) for line in report.splitlines()
      if " validation " in line]
    assert len(scores) == 2
    winner = min(range(2), key=lambda i: scores[i]["loss"])
    assert report.splitlines()[-1] == f"selected epoch {winner + 1}"
    assert json.loads(score) == scores[winner]
    (folder / "score.json").write_text(score, encoding="utf-8")
  command(python, "-I", "-c", """
import json
from pathlib import Path
import sys
sys.modules["goo_bpe"] = None
import byte_lm

model = byte_lm.load_checkpoint("codes.pt")
assert len(byte_lm.bpe_vocabulary(model)) == 9
standalone = byte_lm.load_model("model.pt")
trained = byte_lm.load_model("answers.pt")
merged = byte_lm.load_model("merged.pt")
adapted = byte_lm.load_adapted_model("model.pt", "adapter.pt")
rebuilt = byte_lm.load_model("rebuilt.pt")
for other in (adapted, rebuilt):
  assert byte_lm.bpe_vocabulary(other) == byte_lm.bpe_vocabulary(model)
  for key, weight in merged.state_dict().items():
    assert weight.equal(other.state_dict()[key])
assert byte_lm.bpe_vocabulary(merged) == byte_lm.bpe_vocabulary(model)
assert merged["head"].weight.equal(standalone["head"].weight)
assert not merged["layer"].linear1.weight.equal(standalone["layer"].linear1.weight)
assert byte_lm.evaluate_records(merged, "held.jsonl") == json.loads(Path("merged.json").read_text())
assert byte_lm.bpe_vocabulary(trained) == byte_lm.bpe_vocabulary(model)
assert byte_lm.generate_bytes(trained, b"ab", max_new_tokens=1)[1][0] == 256
assert not trained["head"].weight.equal(standalone["head"].weight)
scores = byte_lm.evaluate_records(trained, "held.jsonl")
assert scores["rows"] == 1 and scores["tokens"] == 2
assert scores == json.loads(Path("score.json").read_text())
assert byte_lm.bpe_vocabulary(standalone) == byte_lm.bpe_vocabulary(model)
assert byte_lm.generate_bytes(standalone, b"abab", 2) == byte_lm.generate_bytes(model, b"abab", 2)
data, ids = byte_lm.generate_bytes(model, b"abab", max_new_tokens=2)
assert ids[:2] == [256, 256] and len(ids) == 4 and data.startswith(b"abab")
assert json.loads(Path("codes.json").read_text()) == {"text": data.decode("utf-8", "replace"), "ids": ids}
""", cwd=folder)


def check_training(folder):
  # Reuse the host's PyTorch installation. All Goo modules must come from
  # the new environment. Neither source directories nor PYTHONPATH participate.
  base = project / "workloads"
  ops = build(folder / "ops", base / "train_ops", "extension", "--requires", "torch")
  for target in ["python", "extension"]:
    model = build(folder / target, base / "byte_lm", target)
    example = build(folder / ("learn_" + target), base / "learn_records", target)
    epoch = build(folder / ("epoch_" + target), base / "causal_epoch", target)
    predictor = build(folder / ("predictor_" + target), base / "byte_predictor", target)
    python = environment(folder / (target + "_env"), system=True)
    bpe = build(folder / ("bpe_" + target), project / "packages/bpe", target)
    keyword = build(folder / ("keyword_" + target), project / "tests/fixtures/keyword_model", target)
    decoder = build(folder / ("decoder_" + target), base / "rotary_lm", target)
    install(python, epoch, keyword, decoder, predictor)
    transfer = "--save" if target == "python" else "--load"
    print(command(python, "-I", project / "tests/rotary_decoder.py", "installed", transfer,
      folder / "decoder.pt", cwd=folder).strip())
    print(command(python, "-I", project / "tests/fixtures/keyword_forward.py", cwd=folder).strip())
    print(command(python, "-I", project / "tests/causal_epoch.py", "--installed", cwd=folder).strip())
    print(command(python, "-I", project / "tests/byte_predictor.py", "--installed", cwd=folder).strip())
    install(python, ops, model, example)
    print(command(python, "-I", project / "tests/loader_iteration.py", "--installed", cwd=folder).strip())
    check_saved_tokenizer(python, folder, target == "python")
    install(python, bpe)
    path = command(python, "-I", "-c", """
from importlib.metadata import requires
from pathlib import Path
import sys
import torch
import byte_lm
import train_ops
import goo_bpe
import struct

for module in [byte_lm, train_ops]:
  assert requires(module.__name__) == ["torch"]
  assert Path(module.__file__).is_relative_to(sys.prefix)
assert byte_lm.learning_rate(1, peak=0.004, warmup_steps=2) == 0.002
assert not torch.distributed.is_initialized()
try:
  byte_lm.data_parallel(byte_lm.create_model())
except ValueError as error:
  assert "initialized" in str(error)
else:
  raise AssertionError("created a replica without a process group")
torch.set_num_threads(1)
model = byte_lm.create_transformer(options={"context": 5})
optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
rows = byte_lm.token_windows(b"abcdefghi", context=5)
assert torch.equal(rows, byte_lm.token_windows(b"abcdefghi", "u8", 256, 5, "cpu"))
byte_lm.set_micro_batch_size(rows=3, model=model)
byte_lm.set_max_grad_norm(model, 0.02)
assert byte_lm.last_grad_norm(model) is None
loss = byte_lm.train_adamw(model, targets=rows[:, 1:], inputs=rows[:, :-1], optimizer=optimizer)
assert loss.isfinite() and not loss.requires_grad
assert all(s["step"].item() == 1 for s in optimizer.state.values())
norm = byte_lm.last_grad_norm(model)
assert norm.isfinite() and not norm.requires_grad and norm > 0.02
assert torch.cat([p.grad.flatten() for p in model.parameters()]).norm() <= 0.020001
byte_lm.set_max_grad_norm(model, 0.0)
assert byte_lm.last_grad_norm(model) is None
byte_lm.set_attention(model, "sdpa")
byte_lm.set_activation_checkpointing(model, enabled=True)
examples = [([7, 1, 0, 5], 2), ([1, 7], 1), ([3, 4, 2], 2)]
loader = torch.utils.data.DataLoader(examples, batch_size=2, num_workers=0,
  collate_fn=byte_lm.make_supervised_collator(model, pad_id=7))
for i, (inputs, targets) in enumerate(loader):
  if i == 0:
    assert inputs.tolist() == [[7, 1, 0], [1, 7, 7]]
    assert targets.tolist() == [[-100, 0, 5], [7, -100, -100]]
  else:
    assert targets.tolist() == [[-100, 2]]
  assert byte_lm.train_adamw(model, optimizer, inputs, targets).isfinite()
assert all(s["step"].item() == 3 for s in optimizer.state.values())
byte_lm.set_activation_checkpointing(model, False)
byte_lm.save_model(model, "causal.pt")
causal = byte_lm.load_model("causal.pt")
assert causal.goo_attention == "sdpa"
prefix = rows[:, :2]
assert torch.equal(byte_lm.generate(causal, prefix, 5), byte_lm.generate(causal, prefix, 5, use_cache=True))
assert torch.equal(byte_lm.logits(causal, rows[:, :-1]), byte_lm.logits(model, rows[:, :-1]))
byte_lm.set_attention(model, "masked")
assert byte_lm.make_collator(model)([[0, 1]])[1].item() == 1
with open("valid.txt", "w", encoding="utf-8") as output:
  output.write("hello from Goo")
report = byte_lm.evaluate(model, "valid.txt")
assert report["tokens"] == 13
assert report == byte_lm.evaluate_batched(model, "valid.txt", batch_size=16)
torch.save(model.state_dict(), "weights.pt")
loaded = byte_lm.load_weights("weights.pt", options=byte_lm.model_config(model))
ids = byte_lm.generate(loaded, rows, max_new_tokens=4)
assert torch.equal(ids, byte_lm.generate(model, rows, 4))
assert ids.shape == (4, 10)
# Fit once. Training, held-out data and prompt use the same ID mapping.
assert Path(goo_bpe.__file__).is_relative_to(sys.prefix)
training = b"abcde " * 80
held_out = b"abcd f " * 8
vocab = goo_bpe.train(training, limit=260)
size = goo_bpe.vocab_size(vocab)
assert size == 260
Path("merges.bpe").write_bytes(vocab)
def pack(data):
  ids = goo_bpe.encode(data, vocab)
  first, state = goo_bpe.encode_packed_chunk(data[:7], vocab)
  rest, state = goo_bpe.encode_packed_chunk(data[7:], vocab, state, final=True)
  assert first + rest == struct.pack(f"<{len(ids)}H", *ids) and state == b""
  return first + rest
model = byte_lm.create_transformer(options={"context": 4, "vocab_size": size, "tie_embeddings": True})
assert model["tokens"].weight is model["head"].weight
parts = goo_bpe.encode_batch([b"a", b"b"], vocab)
assert parts == [[97], [98]]
collate = byte_lm.make_text_collator(model, vocab=vocab)
loader = torch.utils.data.DataLoader([{"prompt": "a", "completion": "b"}], collate_fn=collate)
x, y = next(iter(loader))
assert x.tolist() == [parts[0]] and y.tolist() == [parts[1]]
rows = byte_lm.token_windows(pack(training), format="u16le", vocab_size=size, context=4)
assert rows.max() == size - 1
optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
loss = byte_lm.train_adamw(model, optimizer, rows[:, :-1], rows[:, 1:])
assert loss.isfinite()
Path("held_out.bin").write_bytes(pack(held_out))
report = byte_lm.evaluate(model, "held_out.bin", format="u16le")
assert report["tokens"] == len(goo_bpe.encode(held_out, vocab)) - 1
torch.save(model.state_dict(), "packed.pt")
loaded = byte_lm.load_weights("packed.pt", options=byte_lm.model_config(model))
assert loaded["tokens"].weight is loaded["head"].weight
vocab = Path("merges.bpe").read_bytes()
prompt = torch.tensor([goo_bpe.encode(b"abcde ", vocab)])
ids = byte_lm.generate(loaded, prompt, max_new_tokens=8)
assert torch.equal(ids, byte_lm.generate(model, prompt, 8))
byte_lm.save_model(model, "trained.pt", vocab=vocab)
restored = byte_lm.load_model("trained.pt")
assert restored["tokens"].weight is restored["head"].weight
assert byte_lm.bpe_vocabulary(restored) == vocab
assert torch.equal(ids, byte_lm.generate(restored, prompt, 8))
assert torch.equal(ids, byte_lm.generate(restored, prompt, 8, use_cache=True))
assert byte_lm.generate_bytes(restored, b"abcde ", 8, use_cache=True)[1] == ids[0].tolist()
assert goo_bpe.decode(ids[0].tolist(), vocab).startswith(b"abcde ")
print(byte_lm.__file__)
""", cwd=folder).strip()
    assert Path(path).suffix == (".pyc" if target == "python" else ".so")
    if target == "python":
      check_installed_entry(python, folder)
    if os.environ.get("GOO_TEST_GLOO") == "1":
      result = command(python, "-I", project / "tests/parallel_epoch.py", "installed", cwd=folder)
      assert result.count("parallel checks passed") == 2, result
      print(version, target, "two installed rotary workers matched the single-process loop")
      result = command(python, "-I", project / "tests/data_parallel.py", "--installed", cwd=folder)
      assert result.count("optimizer and all parameters matched") == 4, result
      assert result.count("6 independent updates matched") == 4, result
      assert result.count("interrupted publication passed") == 2, result
      print(version, target, "two installed Gloo workers matched PyTorch")
    for extra in [[], ["--kernels"]]:
      result = command(python, "-I", project / "tests/byte_lm.py", path, "cpu", *extra, cwd=folder)
      assert "matched logits, loss, gradients and weights" in result
      print(version, target, result.strip().splitlines()[-1])


with tempfile.TemporaryDirectory(prefix="goo-wheel-") as temp:
  if sys.argv[2] == "training":
    # This client suite uses CPU tensors throughout. Avoid initializing
    # CUDA in optimizer.step() even on a host with a busy accelerator.
    os.environ["CUDA_VISIBLE_DEVICES"] = ""
    check_training(Path(temp))
  else:
    check_basic(Path(temp))
