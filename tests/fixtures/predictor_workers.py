"""Run the compiled collator in actual DataLoader workers."""

from pathlib import Path
import sys
import torch
from torch.utils.data import DataLoader

sys.path.insert(0, str(Path.cwd()))
import client


def run():
  torch.set_num_threads(1)
  torch.manual_seed(42)
  model = client.make_predictor()
  rows = [torch.tensor(xs) for xs in [[0, 1], [2, 0, 3], [4, 5], [0, 6, 7, 8], [9, 0]]]
  loader = DataLoader(
    rows,
    batch_size=2,
    collate_fn=client.prepare,
    num_workers=2,
    # A worker can finish collating and still fail to share its
    # tensors through a local socket. Bound the wait for that message.
    timeout=60,
    multiprocessing_context="spawn",
    generator=torch.Generator().manual_seed(42),
    shuffle=True,
  )
  observed = []

  def check(ids, mask, logits):
    assert torch.equal(logits, model(input_ids=ids, attention_mask=mask)["logits"])
    observed.extend(tuple(row[m].tolist()) for row, m in zip(ids, mask, strict=True))
    return True

  assert client.visit(model, loader, check) == 3
  reference = DataLoader(
    rows,
    batch_size=2,
    collate_fn=client.prepare,
    generator=torch.Generator().manual_seed(42),
    shuffle=True,
  )
  expected = []
  for batch in reference:
    for row, keep in zip(batch["input_ids"], batch["attention_mask"], strict=True):
      expected.append(tuple(row[keep].tolist()))
  assert observed == expected


if __name__ == "__main__":
  run()
