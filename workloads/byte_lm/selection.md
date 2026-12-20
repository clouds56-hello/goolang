# Selecting a model on held-out data

Training loss alone can favor a later model that has begun memorizing
the corpus. Use [`GOO_BEST_STATE`](README.md#save-the-best-validation-checkpoint)
to select a model with one held-out file. Reserve a separate test file
to measure the choice once the training settings are fixed.

## Compare the winner with the latest model

This CPU experiment uses three documents from the same revision.
The training input has 28,713 bytes. Validation scores 4,868 predicted
bytes and the independent test scores 6,972. Start in the repository
root in a fresh shell with Goo and a matching CPython 3.14 environment
with PyTorch.

```sh
mkdir -p target/models
goo build workloads/byte_lm -t native -o target/trainer
git show f97736c:docs/targets.md > target/models/train.md
git show f97736c:docs/macros.md > target/models/validation.md
git show f97736c:docs/roadmap.md > target/models/test.md
export GOO_CORPUS=target/models/train.md GOO_EVAL_CORPUS=target/models/validation.md
export GOO_DEVICE=cpu GOO_STEPS=768 GOO_EVAL_EVERY=64 GOO_LOSS_LAYOUT=flat
export GOO_LAYERS=2 GOO_WIDTH=64 GOO_HEADS=4 GOO_FF_WIDTH=256
export GOO_BATCH_SIZE=16 GOO_CONTEXT=64 GOO_LEARNING_RATE=0.003
for seed in 42 43 44; do
  echo "seed $seed"
  GOO_SEED="$seed" GOO_BEST_STATE="target/models/best_$seed.pt" \
    GOO_SAVE_STATE="target/models/latest_$seed.pt" target/trainer
done
```

All models ran 768 updates. The native trainer checked validation
every 64 updates. Reload the six full states with the bytecode module
to verify the stored scores and evaluate the test data. Run the
following example in the same environment.

```sh
goo build workloads/byte_lm -t python --out-dir target/selection_api
PYTHONPATH=target/selection_api python3 -P
```

```python
from pathlib import Path

import byte_lm
import torch

torch.set_num_threads(1)
root = Path("target/models")
for seed in [42, 43, 44]:
  for which in ["best", "latest"]:
    path = root / f"{which}_{seed}.pt"
    state = torch.load(path, map_location="cpu", weights_only=True)
    model = byte_lm.load_checkpoint(str(path))
    valid = byte_lm.evaluate(model, str(root / "validation.md"))
    test = byte_lm.evaluate(model, str(root / "test.md"))
    record = state["best_validation"]
    if which == "best":
      assert state["step"] == record["step"] and valid["loss"] == record["loss"]
      selected = record
    else:
      assert record == selected and state["step"] == 768
      assert record["loss"] <= valid["loss"]
    print(seed, which, state["step"], valid["loss"], test["loss"], test["tokens"])
```

On a Ryzen 9 5900X with one PyTorch thread, CPython 3.14 and
PyTorch 2.15.0, the mean losses in nats per byte were as follows.
Smaller is better.

| Seed | Selected step | Selected validation | Latest validation | Selected test | Latest test |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 42 | 640 | 2.835470 | 2.837611 | 2.378960 | 2.376100 |
| 43 | 576 | 2.818701 | 2.893994 | 2.403357 | 2.407230 |
| 44 | 576 | 2.816267 | 2.866516 | 2.361694 | 2.394321 |

All three selected models scored better on the validation file.
Two also scored better on the independent test. For seed 42 the
latest model scored slightly better on the test. Selecting the
minimum of repeated evaluations can favor quirks of the validation
data. This small example uses related documents from one project.
Use representative splits before drawing conclusions about a
different training run.
