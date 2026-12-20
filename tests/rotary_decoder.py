"""Compare the Goo decoder with an independent row-by-row PyTorch model."""

import argparse
from copy import deepcopy
import gc
from importlib.metadata import requires
import inspect
from pathlib import Path
import sys
import weakref

import torch
from torch import nn
from torch.nn import functional

sys.path.insert(0, str(Path(__file__).resolve().parent))
from rotary_reference import Reference
from rotary_generation import verify as verify_generation
from rotary_sampling import verify as verify_sampling
from rotary_compact import check_layouts
from rotary_loss import check_chunks
from rotary_scoring import check_scoring
from rotary_replay import check_replay
from rotary_tying import check_tying
from rotary_transfer import check_transfer
from rotary_lora import check_lora
from rotary_adapter_state import check_adapter_state
sys.path.pop(0)

parser = argparse.ArgumentParser()
parser.add_argument("root")
parser.add_argument("--cuda", action="store_true")
parser.add_argument("--save", type=Path)
parser.add_argument("--load", type=Path)
args = parser.parse_args()
if args.root != "installed":
  sys.path.insert(0, str(Path(args.root).resolve()))
import causal_epoch
import rotary_lm

if args.root == "installed":
  for api in (causal_epoch, rotary_lm):
    assert Path(api.__file__).is_relative_to(sys.prefix)
    assert requires(api.__name__) == ["torch"]

device = "cuda" if args.cuda else "cpu"
torch.set_num_threads(1)
torch.manual_seed(817)
if args.cuda:
  torch.use_deterministic_algorithms(True)


def exact(actual, expected):
  torch.testing.assert_close(actual, expected, atol=0, rtol=0)


def invalid(exception, call):
  try:
    call()
  except exception:
    return
  raise AssertionError(f"expected {exception.__name__}")


def run_guide():
  for name in ["0220-rotary-decoder.md", "0233-chunked-projection-loss.md",
      "0234-grouped-query-attention.md", "0237-rotary-weight-tying.md",
      "0238-python-callback-defaults.md", "0243-rotary-low-rank-adapters.md",
      "0244-rotary-adapter-state.md"]:
    rfc = Path(__file__).resolve().parent.parent / "rfcs" / name
    example = rfc.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
    exec(compile(example, str(rfc), "exec"), {})


def validation(compact):
  for kwargs in [
    dict(vocab_size=1), dict(width=-1), dict(heads=0), dict(layers=0),
    dict(max_length=0), dict(ff_width=-4), dict(width=15, heads=3),
    dict(width=32, heads=3), dict(width=4, heads=8),
    dict(kv_heads=-1), dict(kv_heads=8), dict(heads=4, kv_heads=3),
    dict(padding_idx=-2), dict(padding_idx=11),
    dict(rms_norm_eps=0.0), dict(rms_norm_eps=float("nan")), dict(rms_norm_eps=float("inf")),
    dict(rope_theta=0.999), dict(rope_theta=float("nan")), dict(rope_theta=float("inf")),
  ]:
    invalid(ValueError, lambda: rotary_lm.make_decoder(**{"vocab_size": 11, **kwargs}))
  invalid(TypeError, lambda: rotary_lm.make_decoder(12, layers=True))
  invalid(TypeError, lambda: rotary_lm.make_decoder(12, kv_heads=True))
  invalid(TypeError, lambda: rotary_lm.make_decoder(12, compact_attention=1))
  invalid(TypeError, lambda: rotary_lm.make_decoder(12, checkpoint_blocks=1))
  invalid(TypeError, lambda: rotary_lm.make_decoder(12, tie_embeddings=1))
  torch.manual_seed(552)
  model = rotary_lm.make_decoder(11, max_length=6, compact_attention=compact).to(device)
  after = torch.get_rng_state()
  torch.manual_seed(552)
  same = rotary_lm.make_decoder(11, max_length=6, compact_attention=compact, kv_heads=4).to(device)
  assert torch.equal(after, torch.get_rng_state())
  exact(model.state_dict(), same.state_dict())
  assert model.config == same.config
  expected = dict(vocab_size=11, width=64, layers=2, heads=4, ff_width=128, max_length=6)
  if compact:
    expected["compact_attention"] = True
  assert model.config == expected
  for forward in (model.forward, model.forward_hidden):
    assert str(inspect.signature(forward)) == "(input_ids, attention_mask=None)"
  ids = torch.arange(6, device=device).view(2, 3)
  mask = torch.ones_like(ids)
  for forward in (model, model.forward_hidden):
    invalid(TypeError, lambda: forward(attention_mask=mask))
    invalid(TypeError, lambda: forward(ids, input_ids=ids))
    invalid(TypeError, lambda: forward(ids, None, attention_mask=mask))
    exact(forward(input_ids=ids), forward(ids, None))
    exact(forward(ids), forward(ids, attention_mask=None))
  ordinary = model(ids, None).square().sum()
  implicit = model(**{"input_ids": ids}).square().sum()
  exact(torch.autograd.grad(implicit, tuple(model.parameters())),
    torch.autograd.grad(ordinary, tuple(model.parameters())))
  invalid(TypeError, lambda: model(ids, attention_mask=mask, unrelated=True))
  for value in [
    None, ids.tolist(), ids.float(), ids.int(), ids[0], ids.unsqueeze(0), ids[:, :0],
    ids[:0], ids.repeat(1, 3), ids - 1, ids + 6, ids.to_sparse(), ids.to("meta"),
  ]:
    invalid(ValueError, lambda: model(value, None))
  for value in [
    False, mask.tolist(), mask.float(), mask.byte(), mask + 1, -mask, mask[0],
    mask[:1], mask[:, :2], mask.unsqueeze(0), mask.to_sparse(), mask.to("meta"),
  ]:
    invalid(ValueError, lambda: model(ids, value))
  # An out-of-vocabulary pad would still reach the embedding operation.
  invalid(ValueError, lambda: model(ids - 1, ids != 0))
  if args.cuda:
    invalid(ValueError, lambda: model(ids.cpu(), None))
    invalid(ValueError, lambda: model(ids, mask.cpu()))
  logits = model(ids, torch.zeros_like(ids))
  exact(logits, torch.zeros_like(logits))
  logits.sum().backward()
  for p in model.parameters():
    exact(p.grad, torch.zeros_like(p))
  assert model(ids, None).isfinite().all()


def isolation(compact):
  for heads, width, length in [(1, 2, 1), (3, 18, 9), (4, 32, 19)]:
    model = rotary_lm.make_decoder(19, width, heads, 2, 31, length, compact).double().to(device).eval()
    other = Reference(**model.config).double().to(device).eval()
    other.load_state_dict(model.state_dict())
    ids = torch.randint(19, (3, length * 2), device=device)[:, ::2]
    mask = torch.ones_like(ids, dtype=torch.bool)
    mask[0, 0::3] = False
    mask[1, 2:] = False
    mask[2] = False
    close = dict(atol=2e-12, rtol=2e-12)
    with torch.no_grad():
      output = model(input_ids=ids, attention_mask=mask)
      assert output.shape == (*ids.shape, 19) and output.dtype == torch.float64
      torch.testing.assert_close(output, other(ids, mask), **close)
      for value in (mask.int(), mask.long(), mask[:, :, None].expand(-1, -1, 2)[:, :, 1]):
        exact(model(ids, value), output)
      # Arbitrary padding IDs and unrelated rows have no effect.
      changed = ids.clone()
      changed[~mask] = (changed[~mask] + 1) % 19
      exact(model(changed, mask), output)
      changed[1:] = (changed[1:] + 2) % 19
      exact(model(changed, mask)[0], output[0])
      plain = model(ids, None)
      torch.testing.assert_close(plain, other(ids, None), **close)
      torch.testing.assert_close(plain, model(ids, torch.ones_like(ids)), **close)
      if length > 1:
        prefix = length // 2
        changed = ids.clone()
        changed[:, prefix:] = (changed[:, prefix:] + 5) % 19
        exact(model(changed, None)[:, :prefix], plain[:, :prefix])
        exact(model(changed, mask)[:, :prefix], output[:, :prefix])
        torch.testing.assert_close(model(ids[:, :prefix], None), plain[:, :prefix], **close)
        padded = torch.zeros_like(mask)
        padded[:, length - 3:] = True
        torch.testing.assert_close(model(ids, padded)[:, -3:], model(ids[:, -3:], None), **close)


def batches():
  result = []
  for index, (rows, length) in enumerate([(4, 11), (1, 7), (2, 4), (3, 9), (2, 8)]):
    ids = torch.randint(31, (rows, length), device=device)
    mask = torch.ones_like(ids)
    mask[0, 0] = 0
    if rows > 1:
      mask[-1, -2:] = 0
    if index == 0:
      mask[1].zero_()
      mask[2, 3:6] = 0
    labels = ids.clone()
    labels[0, 2] = -100
    result.append(dict(attention_mask=mask, input_ids=ids, labels=labels))
  return result


def objective(row, model):
  valid = row["attention_mask"].bool()
  targets = row["labels"][:, 1:].clone()
  targets[~valid[:, 1:] | ~valid[:, :-1]] = -100
  logits = model(row["input_ids"], valid)
  loss = functional.cross_entropy(logits[:, :-1].flatten(0, 1), targets.flatten(), reduction="sum")
  return loss, int(targets.ne(-100).sum())


def training(dtype, compact, chunk=0, kv_heads=0, replay=False, tied=False, selected=False):
  torch.manual_seed(821)
  heads = 4 if kv_heads else 3
  model = rotary_lm.make_decoder(31, 24, heads, 2, 47,
    compact_attention=compact, kv_heads=kv_heads, checkpoint_blocks=replay, tie_embeddings=tied)
  rotary_lm.move_decoder(model.to(dtype), device)
  assert (model.head.weight is model.tokens.weight) == tied
  assert model.config.get("kv_heads", 0) == kv_heads
  for block in model.blocks:
    assert block.q_proj.weight.shape == block.out_proj.weight.shape == (24, 24)
    dim = 24 // heads * (kv_heads or heads)
    assert block.k_proj.weight.shape == block.v_proj.weight.shape == (dim, 24)
  control = Reference(**model.config).to(device, dtype)
  if tied:
    control.tokens.weight = control.head.weight
  control.load_state_dict(model.state_dict())
  assert len(list(model.parameters())) == 21 - int(tied)
  data = batches()
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.001, eps=1e-6)
  other = torch.optim.AdamW(control.parameters(), lr=0.001, eps=1e-6)
  close = dict(atol=1e-10, rtol=1e-9) if dtype == torch.float64 else dict(atol=3e-6, rtol=3e-5)
  deltas = []
  seen = []
  events = []
  hook = model.register_forward_hook(lambda module, args, result: events.append(result.shape))
  for row in data:
    x, mask = row["input_ids"], row["attention_mask"]
    with torch.no_grad():
      torch.testing.assert_close(model(x, mask), control(x, mask), **close)
  assert len(events) == len(data)
  hook.remove()

  def observe(report):
    start = 2 * len(seen)
    seen.append(report["updates"])
    other.zero_grad(set_to_none=True)
    count, total = 0, 0.0
    for row in data[start:start + 2]:
      loss, tokens = objective(row, control)
      loss.backward()
      count += tokens
      total += loss.item()
    assert report["tokens"] == count
    torch.testing.assert_close(report["loss"], total / count, **close)
    for p in control.parameters():
      p.grad.div_(count)
    nn.utils.clip_grad_norm_(control.parameters(), 0.25, error_if_nonfinite=True)
    for name, p in model.named_parameters():
      grad = control.get_parameter(name).grad
      torch.testing.assert_close(p.grad, grad, **close)
      deltas.append((p.grad - grad).abs().max().item())
    other.step()
    torch.testing.assert_close(model.state_dict(), control.state_dict(), **close)
    torch.testing.assert_close(optimizer.state_dict(), other.state_dict(), **close)

  options = dict(loss_chunk_size=chunk, project_targets_only=selected)
  result = causal_epoch.train_epoch(model, optimizer, iter(data), accumulate=2,
    max_grad_norm=0.25, on_update=observe, **options)
  assert seen == [1, 2, 3] and result["updates"] == 3 and result["batches"] == 5
  assert all(p.grad is None for p in model.parameters())
  validation = causal_epoch.evaluate(model, iter(data), **options)
  assert validation["tokens"] == result["tokens"] and validation["loss"] < result["loss"]
  dense = causal_epoch.evaluate(model, data)
  for key in validation:
    torch.testing.assert_close(validation[key], dense[key], **close)
  print(dtype, "chunk", chunk, "kv_heads", kv_heads or heads, "replay", replay, "tied", tied,
    "selected", selected, len(deltas),
    "gradients, weights, AdamW and validation matched, max gradient error", max(deltas))
  return model, optimizer, data


def transfer(model, optimizer, data):
  def filename(path):
    return path.with_suffix(".compact.pt") if model.config.get("compact_attention") else path

  if not args.save and not args.load:
    return
  # Hold a copy of step three. Compare the next step to the uninterrupted
  # run on the writer's host, including moments and predictions.
  start = dict(config=model.config, weights=deepcopy(model.state_dict()),
    optimizer=deepcopy(optimizer.state_dict()))
  if args.load:
    record = torch.load(filename(args.load), weights_only=True)
    exact(start, record["start"])
    model = rotary_lm.make_decoder(**record["start"]["config"]).to(device)
    model.load_state_dict(record["start"]["weights"])
    optimizer = torch.optim.AdamW(model.parameters())
    optimizer.load_state_dict(record["start"]["optimizer"])
  report = causal_epoch.train_epoch(model, optimizer, data[:2], accumulate=2)
  assert report["updates"] == 1
  final = dict(weights=model.state_dict(), optimizer=optimizer.state_dict(),
    predictions=model(data[0]["input_ids"], None).detach(), report=report)
  if args.load:
    exact(final, record["final"])
    print("cross-host weights, optimizer, fourth update and predictions matched")
  if args.save:
    torch.save(dict(start=start, final=final), filename(args.save))


def mixed_precision(compact, kv_heads=0, replay=False):
  if args.cuda and not torch.cuda.is_bf16_supported():
    return
  torch.manual_seed(70)
  model = rotary_lm.make_decoder(31, 64, 4, 2, 128,
    compact_attention=compact, kv_heads=kv_heads, checkpoint_blocks=replay).to(device)
  control = Reference(**model.config).to(device)
  control.load_state_dict(model.state_dict())
  row = batches()[0]
  ids, mask = row["input_ids"], row["attention_mask"]
  labels = row["labels"]
  expected = control(ids, mask)
  valid = mask[:, :-1].bool() & mask[:, 1:].bool()
  targets = labels[:, 1:].masked_fill(~valid, -100)

  def loss(logits):
    return functional.cross_entropy(logits[:, :-1].float().flatten(0, 1), targets.flatten())

  loss(expected).backward()
  with torch.autocast(device, dtype=torch.bfloat16):
    actual = model(input_ids=ids, attention_mask=mask)
    assert actual.dtype == torch.bfloat16
    result = loss(actual)
  result.backward()

  def relative(x, y):
    return float((x.float() - y).norm() / y.norm())

  with torch.no_grad():
    output_error = relative(actual, expected)
    errors = [relative(p.grad, control.get_parameter(name).grad) for name, p in model.named_parameters()]
    assert output_error < 0.02 and all(error < 0.05 for error in errors), (output_error, errors)
    print(device, "BF16 vs FP32 relative L2 error, logits", output_error, "worst gradient", max(errors))


  def autocast(forward):
    def mixed(*args, **kwargs):
      with torch.autocast(device, dtype=torch.bfloat16):
        return forward(*args, **kwargs)

    return mixed

  model.forward_hidden = autocast(model.forward_hidden)
  model.project = autocast(model.project)
  optimizer = torch.optim.SGD(model.parameters(), lr=0.0)
  gradients = []

  def check(report):
    for name, p in model.named_parameters():
      gradients.append(relative(p.grad, control.get_parameter(name).grad))

  stats = causal_epoch.train_epoch(model, optimizer, [row], loss_chunk_size=7,
    project_targets_only=replay, on_update=check)
  assert stats["tokens"] == int((targets != -100).sum())
  assert len(gradients) == 21 and max(gradients) < 0.05, gradients
  torch.testing.assert_close(stats["loss"], loss(expected).item(), rtol=0.01, atol=0.001)
  print(device, "chunked BF16 vs FP32 worst gradient relative L2 error", max(gradients))


def captures():
  model = rotary_lm.make_decoder(11, width=8, heads=2, layers=1, ff_width=13).to(device)
  token = weakref.ref(model.tokens)
  owner = weakref.ref(model)
  forward = model.forward
  del model
  gc.collect()
  assert owner() is None and token() is not None
  with torch.no_grad():
    assert forward(input_ids=torch.arange(3, device=device)[None], attention_mask=None).shape == (1, 3, 11)
  del forward
  gc.collect()
  assert token() is None


run_guide()
captures()
check_layouts(rotary_lm, device)
check_layouts(rotary_lm, device, kv_heads=1)
check_chunks(causal_epoch, device)
check_scoring(causal_epoch, device)
check_replay(rotary_lm, device)
check_tying(rotary_lm, device)
check_transfer(rotary_lm, device)
check_lora(rotary_lm, causal_epoch, device, batches(), objective, args)
check_adapter_state(rotary_lm, causal_epoch, device, args)
for compact in (False, True):
  validation(compact)
  isolation(compact)
  mixed_precision(compact)
  training(torch.float64, compact)
  training(torch.float64, compact, 3)
  training(torch.float32, compact, 7)
  transfer(*training(torch.float32, compact))
  mixed_precision(compact, kv_heads=2)
  training(torch.float64, compact, kv_heads=1)
  training(torch.float32, compact, chunk=7, kv_heads=2)
  mixed_precision(compact, kv_heads=2, replay=True)
  training(torch.float64, compact, replay=True)
  training(torch.float32, compact, chunk=7, kv_heads=2, replay=True)
  training(torch.float64, compact, tied=True)
  training(torch.float32, compact, chunk=7, kv_heads=2, replay=True, tied=True)
  training(torch.float64, compact, chunk=3, selected=True)
  training(torch.float32, compact, chunk=7, kv_heads=2, replay=True, tied=True, selected=True)
verify_generation(rotary_lm, device)
verify_sampling(rotary_lm, device)
print(device, rotary_lm.__file__, "rotary decoder checks passed")
