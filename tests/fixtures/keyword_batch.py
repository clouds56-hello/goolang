"""Check live batches against Python, optionally timing the same calls."""

import gc
from statistics import median
import sys
from timeit import Timer
import tracemalloc

sys.path.insert(0, ".")
import keyword_batch as goo

modules = [goo]
if "--baseline" in sys.argv:
  import keyword_baseline
  modules.insert(0, keyword_baseline)


def identity(batch):
  return batch


def forward(model, batch):
  return model(**batch)


def filtered(model, batch):
  inputs = dict(batch)
  inputs.pop("labels")
  return model(**inputs)


def read(**fields):
  return fields["input_ids"]


class Model:
  def __call__(self, **fields):
    return fields["input_ids"]


def measure(width, case, functions, batch, model=None):
  expr = "fn(batch)" if model is None else "fn(model, batch)"
  calls = 100000 if model is None else max(1000, 100000 // width)
  timers = []
  peaks = []
  for fn in functions:
    timer = Timer(expr, globals={"fn": fn, "batch": batch, "model": model})
    timers.append(timer)
    gc.collect()
    timer.timeit(64)
    tracemalloc.start()
    if model is None:
      fn(batch)
    else:
      fn(model, batch)
    peaks.append(tracemalloc.get_traced_memory()[1])
    tracemalloc.stop()
  samples = [[] for _ in timers]
  for run in range(9):
    for offset in range(len(timers)):
      i = (run + offset) % len(timers)
      samples[i].append(timers[i].timeit(calls) * 1e9 / calls)
  values = [f"{median(times):.0f}/{peak}" for times, peak in zip(samples, peaks)]
  print(width, case, *values, flush=True)


def check(width, timing):
  inputs = {"input_ids": object()}
  inputs.update({f"field{i}": object() for i in range(1, width)})
  row = dict(inputs, labels=object())
  expected = list(row.items())
  identities = (identity, *(m.identity for m in modules), goo.explicit_identity)
  forwards = (forward, *(m.forward for m in modules), goo.explicit_forward)
  filters = (filtered, *(m.filtered for m in modules))
  model = Model()
  for fn in identities:
    assert fn(inputs) is inputs
  for functions, batch in [(forwards, inputs), (filters, row)]:
    for fn in functions:
      assert fn(read, batch) is inputs["input_ids"]
      assert fn(model, batch) is inputs["input_ids"]
      received = fn(lambda **fields: fields, batch)
      assert list(received) == list(inputs)
      assert all(received[k] is v for k, v in inputs.items())
      received.clear()
      assert list(row.items()) == expected and list(inputs.items()) == expected[:-1]
  if timing:
    measure(width, "identity", identities, inputs)
    measure(width, "function", forwards, inputs, read)
    measure(width, "instance", forwards, inputs, model)
    measure(width, "filtered", filters, row, model)


timing = "--measure" in sys.argv
if timing:
  columns = "baseline Goo" if len(modules) > 1 else "Goo"
  print("keys case Python", columns, "explicit_PyObject (median ns / peak traced bytes)")
for width in (4, 64, 512):
  check(width, timing)
