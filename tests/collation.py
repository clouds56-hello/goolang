"""Check variable-length causal batches against independent, unpadded examples."""

from contextlib import redirect_stdout
from io import StringIO
import gc
from pathlib import Path
import sys
import weakref

import torch
from torch.nn import functional
from torch.utils.data import DataLoader

root = Path(__file__).resolve().parent
sys.path.insert(0, str(root))
from kernels import load
from transformer_reference import exact, predict, reference

torch.set_num_threads(1)
modules = Path(sys.argv[1]).resolve().parent
apis = [load("byte_lm", sys.argv[1])]
if len(sys.argv) > 2:
  sys.modules["train_ops"] = load("train_ops", modules / "train_ops.so")
  apis.append(load("byte_lm", modules / "ext/byte_lm.so"))


def guide(api, filename):
  rfc = (root.parent / "rfcs" / filename).read_text()
  script = rfc.split("```python\n")[1].split("```")[0]
  expected = rfc.split("```text\n")[1].split("```")[0]
  previous = sys.modules.get("byte_lm")
  sys.modules["byte_lm"] = api
  try:
    with redirect_stdout(StringIO()) as output:
      exec(script, {})
    assert output.getvalue() == expected
  finally:
    if previous is None:
      del sys.modules["byte_lm"]
    else:
      sys.modules["byte_lm"] = previous


def raises(kind, f, *args):
  try:
    f(*args)
  except kind as error:
    return str(error)
  raise AssertionError((f, kind))


def independent(model, examples, kernel):
  # Use separate forward passes, no padding, no ignore index, and
  # sum only the logits that predict a completion token.
  logits, labels = [], []
  for tokens, prompt in examples:
    row = torch.tensor(tokens, dtype=torch.long)
    scores = predict(model, row[None, :-1], kernel)[0]
    logits.append(scores[prompt - 1:])
    labels.append(row[prompt:])
  return functional.cross_entropy(torch.cat(logits), torch.cat(labels))


def compare(api, supervised, flat, kernel):
  config = dict(vocab_size=19, context=8, width=16, heads=2, layers=2, ff_width=31,
    tie_embeddings=supervised)
  torch.manual_seed(42)
  if kernel:
    model = api.create_kernel_transformer("cpu", sys.modules["train_ops"], config)
  else:
    model = api.create_transformer(options=config)
  api.set_loss_layout(model, "flat" if flat else "sequence")
  api.set_micro_batch_size(model, 2 if flat else 0)
  torch.manual_seed(42)
  control = reference(**config, kernel=kernel)
  exact(model.state_dict(), control.state_dict())
  # Per-row GEMMs and batched GEMMs round near-zero gradients
  # differently. Keep AdamW's denominator above that difference.
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.002, eps=0.0001)
  expected = torch.optim.AdamW(control.parameters(), lr=0.002, eps=0.0001)
  rows = [[7, 0], [8, 2, 6, 7, 1], [1, 3, 4], [18, 17, 16, 15, 14, 13, 12, 11, 10],
    [7, 2, 3, 4, 7, 7], [2, 3, 4, 5], [3, 0, 7]]
  prompts = [1, 4, 1, 3, 5, 2, 2] if supervised else [1] * len(rows)
  examples = list(zip(rows, prompts, strict=True))
  make = api.make_supervised_collator if supervised else api.make_collator
  loader = DataLoader(examples if supervised else rows, batch_size=3,
    collate_fn=make(model, pad_id=7), num_workers=0)
  seen = []
  for step, (x, y) in enumerate(loader):
    batch = examples[3 * step:3 * step + 3]
    width = max(len(row) for row, _ in batch) - 1
    assert x.shape == y.shape == (len(batch), width)
    assert x.device.type == y.device.type == "cpu"
    assert x.dtype == y.dtype == torch.long
    assert x.is_contiguous() and y.is_contiguous() and x.data_ptr() != y.data_ptr()
    seen.append(tuple(x.shape))
    for i, (row, p) in enumerate(batch):
      n = len(row) - 1
      assert x[i, :n].tolist() == row[:-1] and torch.all(x[i, n:] == 7)
      assert y[i, p - 1:n].tolist() == row[p:]
      assert torch.all(y[i, :p - 1] == -100) and torch.all(y[i, n:] == -100)
    assert int(y.ne(-100).sum()) == sum(len(row) - p for row, p in batch)

    expected.zero_grad(set_to_none=True)
    wanted = independent(control, batch, kernel)
    wanted.backward()
    expected.step()
    observed = api.train_adamw(model, optimizer, x, y)
    torch.testing.assert_close(observed, wanted.detach())
    for name, value in model.named_parameters():
      other = control.get_parameter(name)
      torch.testing.assert_close(value.grad, other.grad, msg=lambda msg: name + "\n" + msg)
      torch.testing.assert_close(value, other, msg=lambda msg: name + "\n" + msg)
    torch.testing.assert_close(optimizer.state_dict(), expected.state_dict())
  assert seen == [(3, 4), (3, 8), (1, 2)]


def errors_and_lifetime(api):
  model = api.create_transformer(options={"vocab_size": 9, "context": 3})
  for factory in (api.make_collator, api.make_supervised_collator):
    for bad in (-1, 9, 2**31, 2**32, -(2**128)):
      assert "pad_id" in raises(ValueError, factory, model, bad)
    raises(TypeError, factory, model, False)
  collate = api.make_collator(model)
  supervised = api.make_supervised_collator(model, 8)
  ref = weakref.ref(model)
  del model
  gc.collect()
  assert ref() is None
  for items in ([], [[]], [[0]], [[0] * 5], [[0, 1]] * 4097):
    raises(ValueError, collate, items)
  for value in (-1, 9):
    assert "row 2 token 2" in raises(ValueError, collate, [[1, 2], [0, value]])
  for value in (True, 1.0, "1", None):
    raises(TypeError, collate, [[1, value]])
  raises(OverflowError, collate, [[1, 2**31]])
  raises(TypeError, collate, [(1, 2)])
  raises(TypeError, supervised, [[[1, 2], 1]])
  raises(TypeError, supervised, [([1, 2], True)])
  for prompt in (-1, 0, 2, 3):
    assert "row 1" in raises(ValueError, supervised, [([1, 2], prompt)])
  for args in [([1, 2],), ([1, 2], 1, 1)]:
    raises(TypeError, supervised, [args])
  rows = [([1, 2], 1), ([2, 3, 4, 8], 3)]
  x, y = supervised(rows)
  x.fill_(123)
  y.zero_()
  x, y = supervised(rows)
  assert rows[0] == ([1, 2], 1) and rows[1] == ([2, 3, 4, 8], 3)
  assert x.tolist() == [[1, 8, 8], [2, 3, 4]] and y.tolist() == [[2, -100, -100], [-100, -100, 8]]
  samples = [[0, 1], [8], [4, 5]]
  loader = DataLoader(samples, batch_size=1, collate_fn=collate, num_workers=0)
  pending = iter(loader)
  assert next(pending)[1].item() == 1
  raises(ValueError, next, pending)
  assert next(pending)[1].item() == 5
  samples[1].append(0)
  assert [target.item() for _, target in loader] == [1, 0, 5]


def text_records(api):
  model = api.create_model()
  raw = api.make_text_collator(model, prompt_field="question", completion_field="answer", pad_id=42)
  ref = weakref.ref(model)
  del model
  gc.collect()
  assert ref() is None
  samples = [
    {"question": "海\x00", "answer": " e\u0301\n", "id": "1"},
    {"question": "日", "answer": "🦀"},
    {"question": "\t", "answer": " "},
  ]
  loader = DataLoader(samples, batch_size=2, num_workers=0, collate_fn=raw)
  batches = list(loader)
  assert len(batches) == 2 and batches[1][0].shape == (1, 1)
  for index, row in enumerate(samples):
    p = list(row["question"].encode())
    c = list(row["answer"].encode())
    x, y = (batch[index % 2].tolist() for batch in batches[index // 2])
    padding = len(x) + 1 - len(p + c)
    assert x == (p + c)[:-1] + [42] * padding
    assert y == [-100] * (len(p) - 1) + c + [-100] * padding
  for bad in [{}, {"question": "a"}, {"question": "", "answer": "b"}, {"question": "a", "answer": ""}]:
    assert "row 2" in raises(ValueError, raw, [samples[0], bad])
  raises(TypeError, raw, [{"question": "a", "answer": "b", "id": 1}])
  raises(TypeError, raw, [{"question": "a", "answer": b"b"}])
  raises(UnicodeEncodeError, raw, [{"question": "\udfff", "answer": "b"}])
  assert "row 1" in raises(ValueError, raw, [{"question": "q" * 16, "answer": "ab"}])
  huge = [{"question": "a" * 1024, "answer": "b"}] * 2048
  assert "2 MiB" in raises(ValueError, raw, huge)
  raises(ValueError, raw, [])
  raises(ValueError, raw, [samples[0]] * 4097)
  exact(raw(samples[:2]), batches[0])

  magic = b"GBPE\x01"
  vocab = magic + b"a\0b\0\0\x01\0\x01"  # ab, abab
  model = api.create_token_model("cpu", 258)
  for bad in (b"", magic, b"bad", vocab[:-1]):
    raises(ValueError, api.make_text_collator, model, 0, "a", "b", bad)
  for prompt, completion in [("", "b"), ("a", ""), ("same", "same")]:
    raises(ValueError, api.make_text_collator, model, 0, prompt, completion, vocab)
  raises(ValueError, api.make_text_collator, model, 2**32, "a", "b", vocab)
  attached = api.make_text_collator(model, vocab=vocab)
  rows = [{"prompt": "ab", "completion": "abab"}, {"prompt": "a", "completion": "bab"},
    {"prompt": "abababcdef", "completion": "ab"}]
  # Encoding "ab" and "abab" together would begin with 257, not 256.
  expected = api.make_supervised_collator(model)([
    ([256, 257], 1), ([97, 98, 256], 1), ([257, 256, 99, 100, 101, 102, 256], 6),
  ])
  exact(attached(rows), expected)
  model.goo_bpe_vocab = vocab
  from_model = api.make_text_collator(model)
  exact(from_model(rows), expected)
  exact(api.make_text_collator(model, vocab=vocab)(rows), expected)
  raises(ValueError, api.make_text_collator, model, 0, "a", "b", vocab.replace(b"a", b"c"))
  model.goo_bpe_vocab = b"bad"
  raises(ValueError, api.make_text_collator, model)
  exact(from_model(rows), expected)
  ref = weakref.ref(model)
  del model
  gc.collect()
  assert ref() is None
  exact(from_model(rows), expected)


for api in apis:
  guide(api, "0197-causal-batches.md")
  guide(api, "0200-prompt-completion-records.md")
  text_records(api)
  print(api.__file__, "raw and BPE text boundaries, masks and recovery passed", flush=True)
  errors_and_lifetime(api)
  for kernel in [False, True] if len(apis) > 1 else [False]:
    for supervised in [False, True]:
      for flat in [False, True]:
        compare(api, supervised, flat, kernel)
    print(api.__file__, "kernel" if kernel else "default", "unpadded loss, gradients and AdamW passed", flush=True)
