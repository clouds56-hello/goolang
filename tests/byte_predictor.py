"""Compare moving one method or the model and collator with the Python client."""

from contextlib import redirect_stdout
from copy import deepcopy
import gc
from importlib.metadata import requires
import inspect
from io import StringIO
from pathlib import Path
import runpy
import sys
from tempfile import TemporaryDirectory
from unittest.mock import patch
import weakref

import torch
from torch import nn

installed = sys.argv[1] == "--installed"
if not installed:
  sys.path.insert(0, str(Path(sys.argv[1]).resolve()))
import byte_predictor as goo
import causal_epoch

project = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(project / "examples/causal_epoch"))
sys.path.insert(0, str(project / "tests"))
from host import BytePredictor, collate, loader
from transformer_reference import exact

if installed:
  for module in (goo, causal_epoch):
    assert Path(module.__file__).is_relative_to(sys.prefix)
  assert requires("byte_predictor") == ["torch"]

torch.set_num_threads(1)


class Predictor(BytePredictor):
  forward = goo.forward


def check_guide():
  path = project / "rfcs/0287-byte-predictor-forward.md"
  example = path.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
  with patch.object(sys, "path", [str(project), *sys.path]):
    exec(compile(example, str(path), "exec"), {})


def check_child_results(model, batch):
  children = list(model.children())
  for index, invalid in enumerate(["invalid", (batch["input_ids"], None), False]):
    calls = []

    def observe(layer, args):
      calls.append(layer)

    def replace(layer, args, output):
      return invalid

    handles = [layer.register_forward_pre_hook(observe) for layer in children]
    handles.append(children[index].register_forward_hook(replace))
    try:
      model(**batch)
    except TypeError as error:
      assert "Tensor" in str(error), error
      assert calls == children[:index + 1]
    else:
      raise AssertionError("expected a child result check")
    finally:
      for handle in handles:
        handle.remove()


def exact_tensors(actual, expected):
  # Goo's tensor dictionaries are dict subclasses with checked writes.
  assert isinstance(actual, dict) and list(actual) == list(expected)
  for key in expected:
    exact(actual[key], expected[key])


def check_binding(model, pack):
  assert isinstance(model, nn.Module)
  assert model.forward.__self__ is model
  assert str(inspect.signature(model.forward)) == "(input_ids, attention_mask)"
  assert [name for name, _ in model.named_children()] == ["embedding", "recurrent", "output"]
  ref = BytePredictor()
  ref.load_state_dict(model.state_dict())
  rows = [torch.tensor([0, 1, 255]), torch.tensor([2, 0])]
  batch = pack(rows)
  exact_tensors(batch, collate(rows))
  assert batch["attention_mask"].tolist() == [[True] * 3, [True, True, False]]
  events = []

  def observe(layer, args, output):
    events.append(layer)
    if layer is model.embedding:
      return output * 0.5

  handles = [layer.register_forward_hook(observe) for layer in (*model.children(), model)]
  scale = ref.embedding.register_forward_hook(lambda layer, args, output: output * 0.5)
  try:
    exact_tensors(model(**batch), ref(**batch))
    assert events == [*model.children(), model]
  finally:
    scale.remove()
    for handle in handles:
      handle.remove()

  check_child_results(model, batch)
  exact_tensors(model(**batch), ref(**batch))
  exact_tensors(goo.forward(model, **batch), ref(**batch))
  copy = deepcopy(model)
  copy.output = nn.Linear(64, 256)
  with torch.no_grad():
    copy.output.weight.zero_()
    copy.output.bias.fill_(3.0)
    assert (copy(**batch)["logits"] == 3.0).all()
    exact_tensors(model(batch["input_ids"], batch["attention_mask"]), ref(**batch))
  copy.load_state_dict(model.state_dict())
  exact_tensors(copy(**batch), ref(**batch))
  # A compatible replacement can lack a top-level weight. Forward
  # uses only the call, so it must never read that attribute.
  copy.output = nn.Sequential(copy.output)
  assert not hasattr(copy.output, "weight")
  exact_tensors(copy(**batch), ref(**batch))
  reference = weakref.ref(copy)
  del copy
  gc.collect()
  assert reference() is None

  for invalid in [
    lambda: pack([[1], [2]]),
    lambda: model(batch["input_ids"]),
    lambda: model(input_ids=batch["input_ids"], attention_mask=False),
  ]:
    try:
      invalid()
    except TypeError:
      pass
    else:
      raise AssertionError("expected a Python boundary check")


def check_training(path, dtype, make_model, pack):
  torch.manual_seed(42)
  ref = BytePredictor().to(dtype)
  torch.manual_seed(42)
  model = make_model().to(dtype)
  exact(model.state_dict(), ref.state_dict())
  original = list(loader(path, False))
  migrated = list(loader(path, False, pack))
  for batch, expected in zip(migrated, original, strict=True):
    exact_tensors(batch, expected)
  assert len(migrated) == 5 and migrated[-1]["input_ids"].shape == (1, 13)
  exact_tensors(model(**migrated[-1]), ref(**original[-1]))
  expected = []

  def train(net, batches, reference):
    optimizer = torch.optim.AdamW(net.parameters(), lr=0.004)

    def observe(report):
      gradients = {name: p.grad for name, p in net.named_parameters()}
      assert all(grad is not None for grad in gradients.values())
      state = (report, gradients, net.state_dict(), optimizer.state_dict())
      if reference:
        expected.append(deepcopy(state))
      else:
        exact(state, expected.pop(0))

    report = causal_epoch.train_epoch(net, optimizer, batches, accumulate=2,
      max_grad_norm=1.0, on_update=observe)
    assert report["tokens"] == path.stat().st_size - 1 and report["updates"] == 3
    assert all(p.grad is None for p in net.parameters())
    return report

  baseline = train(ref, original, True)
  exact(train(model, migrated, False), baseline)
  assert not expected
  exact(causal_epoch.evaluate(model, migrated), causal_epoch.evaluate(ref, original))
  assert model.training and all(layer.training for layer in model.children())


def check_command(train):
  client = str(project / "examples/causal_epoch/host.py")
  held_out = train.with_name("held_out.bin")
  held_out.write_bytes(bytes(reversed(range(256))))

  def run(*args):
    out = StringIO()
    argv = [client, str(train), str(held_out), *args]
    with redirect_stdout(out), patch.object(sys, "argv", argv):
      runpy.run_path(client, run_name="__main__")
    lines = out.getvalue().splitlines()
    assert len(lines) == 5 and all(line.startswith(f"epoch {i} ") for i, line in enumerate(lines))
    return lines

  with patch.dict(sys.modules, {"byte_predictor": None}):
    expected = run()

  # A matching report alone would also pass if the flag were ignored.
  # Inspect the class dictionary before Python binds the descriptor.
  receivers = []

  def observe(module, inputs):
    if vars(type(module)).get("forward") is goo.forward:
      receivers.append(type(module).__base__.__name__)

  with patch.object(goo, "make_model", wraps=goo.make_model) as make:
    with patch.object(goo, "collate", wraps=goo.collate) as pack:
      hook = nn.modules.module.register_module_forward_pre_hook(observe)
      try:
        assert run("--goo-forward") == expected
      finally:
        hook.remove()
      assert set(receivers) == {"BytePredictor"}
      make.assert_not_called()
      pack.assert_not_called()
      assert run("--goo") == expected
      make.assert_called_once_with()
      assert pack.called


check_guide()
assert Predictor.__init__ is BytePredictor.__init__
assert "forward" not in vars(Predictor())
with TemporaryDirectory() as tmp:
  path = Path(tmp) / "input.bin"
  path.write_bytes(bytes(range(256)) * 8 + bytes(range(13)))
  for factory, pack in ((Predictor, collate), (goo.make_model, goo.collate)):
    check_binding(factory(), pack)
    for dtype in (torch.float32, torch.float64):
      check_training(path, dtype, factory, pack)
  check_command(path)
print(goo.__file__, "Both migrations matched hooks, 3 updates in FP32 and FP64 and all 5 CLI reports")
