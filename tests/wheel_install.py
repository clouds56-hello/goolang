"""Install wheels in local environments and run existing Python clients."""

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
  name = ["--name", "goo_numbers"]
  with tempfile.TemporaryDirectory() as source:
    package = Path(source) / "numbers"
    shutil.copytree(project / "examples/numbers", package, ignore=shutil.ignore_patterns("build"))
    wheels = {target: build(folder / target, package, target, *name)
      for target in ["python", "extension"]}
    wrong = build(folder / "wrong", package, "python", *name,
      minor="3.12" if version != "3.12" else "3.13")
    missing = build(folder / "missing", package, "python", "--name", "missing_test",
      "--requires", "missing-goo-wheel-fixture>=1.0")

  # The same client runs in each fresh environment after deleting the sources.
  client = folder / "client.py"
  client.write_text("""
import goo_numbers as lib
import numbers
from importlib.metadata import version
from pathlib import Path
import sys

assert lib.gcd(54, 24) == 6
assert lib.describe(97) == "97 is prime"
assert lib.SMALLEST_PRIME == 2
assert isinstance(lib.gcd(-7, 0), numbers.Integral)
assert version("goo-numbers") == "0.1.0"
assert Path(lib.__file__).is_relative_to(sys.prefix)
print(Path(lib.__file__).name)
""", encoding="utf-8")
  for target, wheel in wheels.items():
    python = environment(folder / (target + "_env"))
    install(python, wheel)
    file = command(python, "-I", client, cwd=folder).strip()
    assert file == ("goo_numbers.pyc" if target == "python" else "goo_numbers.so")
    assert "supported wheel" in install(python, wrong, fail=True)
    assert "missing-goo-wheel-fixture" in install(python, missing, fail=True)
    assert command(python, "-I", client, cwd=folder).strip() == file
    print(version, target, "isolated client passed, incompatible wheel and absent dependency rejected")


def check_installed_entry(python, folder):
  # Use only files from the client directory and the installed modules.
  (folder / "train.txt").write_text("Small independent training data.\n" * 2, encoding="utf-8")
  (folder / "held_out.txt").write_text("An independent test sentence.\n", encoding="utf-8")
  base = {k: v for k, v in os.environ.items() if not k.startswith("GOO_")}
  base.update(GOO_CORPUS="train.txt", GOO_EVAL_CORPUS="held_out.txt", GOO_SAMPLER="shuffle",
    GOO_MODEL="kernel", GOO_OPTIMIZER="clipped_sgd", GOO_LOSS_LAYOUT="flat")

  def train(steps, **settings):
    env = {**base, "GOO_STEPS": str(steps), **settings}
    return command(python, "-I", "-m", "byte_lm", cwd=folder, env=env)

  assert "saved training state at step 3" in train(3, GOO_SAVE_STATE="state.pt")
  resumed = train(2, GOO_RESUME="state.pt", GOO_CHECKPOINT="resumed.pt")
  direct = train(5, GOO_CHECKPOINT="direct.pt")
  assert "resuming training from step 3" in resumed
  assert "step 5  validation loss" in resumed
  assert resumed.splitlines()[-1] == direct.splitlines()[-1]
  print(command(python, "-I", "-c", """
import torch
a, b = [torch.load(p, weights_only=True) for p in ("direct.pt", "resumed.pt")]
assert a and a.keys() == b.keys() and all(torch.equal(a[k], b[k]) for k in a)
print("installed trainer resumed with", len(a), "matching tensors")
""", cwd=folder).strip())


def check_training(folder):
  # Reuse the host's PyTorch installation. All Goo modules must come from
  # the new environment. Neither source directories nor PYTHONPATH participate.
  base = project / "workloads"
  ops = build(folder / "ops", base / "train_ops", "extension", "--requires", "torch")
  for target in ["python", "extension"]:
    model = build(folder / target, base / "byte_lm", target, "--requires", "torch")
    python = environment(folder / (target + "_env"), system=True)
    install(python, ops, model)
    path = command(python, "-I", "-c", """
from pathlib import Path
import sys
import torch
import byte_lm
import train_ops

for module in [byte_lm, train_ops]:
  assert Path(module.__file__).is_relative_to(sys.prefix)
print(byte_lm.__file__)
""", cwd=folder).strip()
    assert Path(path).suffix == (".pyc" if target == "python" else ".so")
    if target == "python":
      check_installed_entry(python, folder)
    for extra in [[], ["--kernels"]]:
      result = command(python, "-I", project / "tests/byte_lm.py", path, "cpu", *extra, cwd=folder)
      assert "matched logits, loss, gradients and weights" in result
      print(version, target, result.strip().splitlines()[-1])


with tempfile.TemporaryDirectory(prefix="goo-wheel-") as temp:
  if sys.argv[2] == "training":
    check_training(Path(temp))
  else:
    check_basic(Path(temp))
