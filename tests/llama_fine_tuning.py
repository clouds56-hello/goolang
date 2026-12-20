"""Run the command guide and compare its result with unpadded Transformers updates."""

from contextlib import chdir
from copy import deepcopy
import os
from pathlib import Path
import struct
import sys
from tempfile import TemporaryDirectory
from unittest.mock import patch

import torch
from torch.nn import functional


def guide(trainer):
  path = Path(__file__).resolve().parents[1] / "rfcs/0241-rotary-fine-tuning.md"
  example = path.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
  env = {key: value for key, value in os.environ.items() if not key.startswith("GOO_")}
  env.update(TRAINER=str(trainer), HF_HUB_OFFLINE="1", CUDA_VISIBLE_DEVICES="")
  with patch.dict(os.environ, env, clear=True):
    scope = {}
    exec(compile(example, str(path), "exec"), scope)
    return scope["source"]


def reference(model):
  # Read the original Python layout, run one window at a time with no
  # padding and optimize the whole group's mean loss independently.
  data = torch.load("initial.pt", map_location="cpu", weights_only=True)
  model.load_state_dict(data["model"], strict=True)
  opt = torch.optim.AdamW(model.parameters(), lr=0.0001)
  tokens = torch.tensor([item for item, in struct.iter_unpack("<H", Path("train.ids").read_bytes())])
  windows = [tokens[i:i + 9] for i in range(0, len(tokens) - 1, 8)]
  for start in range(0, len(windows), 4):
    opt.zero_grad(set_to_none=True)
    losses = []
    for row in windows[start:start + 4]:
      logits = model(input_ids=row.unsqueeze(0), use_cache=False).logits
      losses.append(functional.cross_entropy(logits[0, :-1], row[1:], reduction="none"))
    torch.cat(losses).mean().backward()
    torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
    opt.step()
  return model


torch.set_num_threads(1)
trainer = Path(sys.argv[1]).resolve(strict=True)
with TemporaryDirectory() as folder, chdir(folder):
  actual = guide(trainer)
  expected = reference(deepcopy(actual))
  state = torch.load("trained.pt", map_location="cpu", weights_only=True)
  assert state["updates"] == 4 and state["training"]["tokens"] == 100
  errors = []
  for key, tensor in actual.state_dict().items():
    wanted = expected.state_dict()[key]
    torch.testing.assert_close(tensor, wanted, rtol=1e-4, atol=1e-5, msg=key)
    errors.append(float((tensor - wanted).abs().max()))
  print(len(errors), "Transformers weights after four updates, max error", max(errors))
