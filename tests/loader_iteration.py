"""Compare every step of the Goo DataLoader example with independent PyTorch."""

from pathlib import Path
import sys

import torch
from torch.nn import functional
from torch.utils.data import DataLoader

if sys.argv[1] != "--installed":
  sys.path.insert(0, str(Path(sys.argv[1]).resolve()))
import byte_lm
import learn_records

sys.path.insert(0, str(Path(__file__).resolve().parent))
from transformer_reference import exact, predict, reference

torch.set_num_threads(1)
if sys.argv[1] == "--installed":
  for module in (byte_lm, learn_records):
    assert Path(module.__file__).is_relative_to(sys.prefix)


def compare(vocab, records, examples):
  config = dict(vocab_size=258 if vocab else 256, context=8,
    width=16, heads=2, layers=2, ff_width=31, tie_embeddings=bool(vocab))
  torch.manual_seed(72)
  model = byte_lm.create_transformer(options=config)
  torch.manual_seed(72)
  control = reference(**config, kernel=False)
  exact(model.state_dict(), control.state_dict())
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.003)
  expected = torch.optim.AdamW(control.parameters(), lr=0.003)
  collate = byte_lm.make_text_collator(model, vocab=vocab)
  requests = []
  steps = []

  def prepare(rows):
    # Loading the next batch must wait for the previous optimizer step.
    assert len(steps) == len(requests)
    requests.append(len(rows))
    # The caller cannot index or replay this batch.
    return iter(collate(rows))

  def verify_step(*_):
    assert len(requests) == len(steps) + 1
    start = 2 * (len(steps) % 3)
    pairs = examples[start:start + 2]
    width = max(len(p) + len(c) for p, c in pairs) - 1
    inputs = torch.zeros(len(pairs), width, dtype=torch.long)
    labels = torch.full_like(inputs, -100)
    for i, (prompt, completion) in enumerate(pairs):
      length = len(prompt) + len(completion) - 1
      inputs[i, :length] = torch.tensor((prompt + completion)[:-1])
      labels[i, len(prompt) - 1:length] = torch.tensor(completion)
    with torch.enable_grad():
      expected.zero_grad(set_to_none=True)
      scores = predict(control, inputs, False)
      functional.cross_entropy(scores.transpose(1, 2), labels).backward()
      expected.step()
    exact(model.state_dict(), control.state_dict())
    exact(optimizer.state_dict(), expected.state_dict())
    for a, b in zip(model.parameters(), control.parameters(), strict=True):
      exact(a.grad, b.grad)
    steps.append(len(pairs))

  optimizer.register_step_post_hook(verify_step)
  options = {"batch_size": 2, "drop_last": False}
  loader = learn_records.make_loader(records, prepare, options)
  assert isinstance(loader, DataLoader) and loader.collate_fn is prepare
  assert options == {"batch_size": 2, "drop_last": False}
  for reserved in ("num_workers", "collate_fn"):
    try:
      learn_records.make_loader(records, prepare, {reserved: None})
    except TypeError:
      pass
    else:
      raise AssertionError(f"replaced {reserved}")

  def train(rows):
    return learn_records.train_epoch(model, optimizer, rows)

  assert train([]) == 0
  assert train(loader) == 3
  cursor = iter(loader)
  assert train(cursor) == 3
  assert train(cursor) == 0
  assert requests == steps == [2, 2, 1] * 2
  error = ValueError("loader failed")

  def broken():
    yield from ()
    raise error

  try:
    train(broken())
  except ValueError as exc:
    assert exc is error
  else:
    raise AssertionError("expected the producer's exception")
  for size in (0, 1, 3):
    try:
      train([iter([None] * size)])
    except ValueError:
      pass
    else:
      raise AssertionError(f"accepted a batch with {size} fields")
  assert train(()) == 0
  assert requests == steps == [2, 2, 1] * 2
  exact(model.state_dict(), control.state_dict())
  exact(optimizer.state_dict(), expected.state_dict())


pairs = [("a", "b"), ("c=", "cat"), ("海", "日"), ("q", "\0!"), ("x", "yes")]
records = [{"prompt": p, "completion": c} for p, c in pairs]
compare(b"", records, [(list(p.encode()), list(c.encode())) for p, c in pairs])

# 256 is ab and 257 is abab. Encode the two fields independently.
vocab = b"GBPE\x01a\0b\0\0\x01\0\x01"
pairs = [("a", "b"), ("ab", "abab"), ("abab", "ab!"), ("b", "ab"), ("a", "bab")]
records = [{"prompt": p, "completion": c} for p, c in pairs]
compare(vocab, records, [
  ([97], [98]), ([256], [257]), ([257], [256, 33]), ([98], [256]), ([97], [98, 256]),
])
print(learn_records.__file__, "12 loader steps matched gradients, parameters and optimizer state")
