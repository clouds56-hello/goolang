"""Keep the same Python DataLoader when moving a training loop and model into Goo."""

import argparse
from pathlib import Path

import torch
from torch import nn
from torch.nn.utils.rnn import pad_sequence
from torch.utils.data import DataLoader

import causal_epoch


class BytePredictor(nn.Module):
  def __init__(self):
    super().__init__()
    self.embedding = nn.Embedding(256, 32)
    self.recurrent = nn.GRU(32, 64, batch_first=True)
    self.output = nn.Linear(64, 256)

  def forward(self, input_ids, attention_mask):
    # Padding is on the right. It cannot affect earlier recurrent states.
    hidden, _ = self.recurrent(self.embedding(input_ids))
    return {"logits": self.output(hidden)}


def collate(rows):
  ids = pad_sequence(rows, batch_first=True)
  lengths = torch.tensor([len(row) for row in rows])
  mask = torch.arange(ids.size(1)) < lengths[:, None]
  return {"input_ids": ids, "attention_mask": mask}


def loader(path, shuffle, collate_fn=collate):
  data = torch.tensor(list(path.read_bytes()), dtype=torch.long)
  # The final byte of one block predicts the first new byte of the next.
  rows = [data[i:i + 65] for i in range(0, len(data) - 1, 64)]
  return DataLoader(rows, batch_size=8, shuffle=shuffle, collate_fn=collate_fn)


def main(train, held_out, rotary, seed, goo=False, *, goo_forward=False):
  if train.samefile(held_out):
    raise ValueError("choose separate training and validation files")
  torch.set_num_threads(1)
  torch.manual_seed(seed)
  collate_fn = collate
  if goo_forward:
    import byte_predictor

    class Predictor(BytePredictor):
      forward = byte_predictor.forward

    model = Predictor()
  elif goo:
    import byte_predictor

    model = byte_predictor.make_model()
    collate_fn = byte_predictor.collate
  elif rotary:
    import rotary_lm

    model = rotary_lm.make_decoder(256, max_length=65)
  else:
    model = BytePredictor()
  optimizer = torch.optim.AdamW(model.parameters(), lr=0.004)
  training = loader(train, True, collate_fn)
  validation = loader(held_out, False, collate_fn)
  for epoch in range(5):
    if epoch:
      report = causal_epoch.train_epoch(model, optimizer, training,
        accumulate=3, max_grad_norm=1.0)
      assert report["tokens"] == train.stat().st_size - 1
    valid = causal_epoch.evaluate(model, validation)
    assert valid["tokens"] == held_out.stat().st_size - 1
    print(f"epoch {epoch}  loss {valid['loss']:.6f}  "
      f"correct {valid['correct']}/{valid['tokens']}")


if __name__ == "__main__":
  parser = argparse.ArgumentParser(description=__doc__)
  parser.add_argument("train", type=Path)
  parser.add_argument("held_out", type=Path)
  model = parser.add_mutually_exclusive_group()
  model.add_argument("--goo-forward", action="store_true", help="move only BytePredictor.forward to Goo")
  model.add_argument("--goo", action="store_true", help="use the Goo byte predictor and collator")
  model.add_argument("--rotary", action="store_true", help="use the Goo rotary decoder")
  parser.add_argument("--seed", type=int, default=42)
  args = parser.parse_args()
  main(args.train, args.held_out, args.rotary, args.seed, args.goo, goo_forward=args.goo_forward)
