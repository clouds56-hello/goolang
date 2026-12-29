"""Exercise real compiled kernels with deterministic CUDA timing choices."""
from pathlib import Path
import sys
from unittest.mock import patch

import tilelang
import torch

module = Path(sys.argv[1]).resolve()
device = sys.argv[2]
sys.path.insert(0, str(module.parent))

import ops

assert Path(ops.__file__).samefile(module)
torch.manual_seed(19)
compile_kernel = tilelang.compile
compiled = []
launched = []
corrupt = False


def observe(*args, **kwargs):
  kernel = compile_kernel(*args, **kwargs)
  index = len(compiled)
  compiled.append(index)

  def launch(*inputs):
    launched.append(index)
    out = kernel(*inputs)
    if corrupt and index == 1:
      return out + 1
    return out

  return launch


def check():
  global corrupt
  x = torch.randn([3, 77], device=device)
  # Corrupt the second schedule. Neither the result nor a cached winner
  # may survive a failed comparison.
  if device == "cuda":
    with patch.object(torch.cuda, "is_current_stream_capturing", return_value=True):
      try:
        ops.step(x)
      except ValueError as exc:
        assert "warm up" in str(exc)
      else:
        raise AssertionError("a cold tune attempted graph capture")
      assert not compiled

    corrupt = True
    try:
      ops.step(x)
    except AssertionError as exc:
      assert "close" in str(exc), exc
    else:
      raise AssertionError("a bad candidate was accepted")
    assert compiled == [0, 1] and launched == [0, 1]
    corrupt = False

  with patch.object(torch.cuda.Event, "elapsed_time") as timer:
    # The first sample of the slower candidate looks faster. Median
    # selection should still pick the second candidate.
    timer.side_effect = [1, 4, 4, 4, 4, 7, 2, 2, 2, 2]
    torch.testing.assert_close(ops.step(x), x)
    expected = 3 if device == "cuda" else 0
    assert compiled[-1] == expected and launched[-1] == expected
    assert timer.call_count == (10 if device == "cuda" else 0)
    count = len(compiled)
    timer.reset_mock()
    timer.side_effect = AssertionError("unexpected timing")
    launched.clear()
    torch.testing.assert_close(ops.step(x + 1), x + 1)
    torch.testing.assert_close(ops.automatic(x), x)
    assert len(compiled) == count and launched == [expected, expected]
    # No default was declared. Pinning the first tuple bypasses tuning
    # and a reference must reuse the same fixed function.
    torch.testing.assert_close(ops.fixed(x), x)
    torch.testing.assert_close(ops.reference(x), x)
    assert len(compiled) == count + 1 and launched[-2:] == [count, count]
    timer.assert_not_called()

    # A different width has a separate key. On ties prefer the first tuple.
    timer.side_effect = [1] * 10
    y = torch.randn([3, 78], device=device)
    torch.testing.assert_close(ops.step(y), y)
    assert launched[-1] == count + 1
    assert timer.call_count == (10 if device == "cuda" else 0)
    assert len(compiled) == count + (3 if device == "cuda" else 2)

    # All three matrix sizes have defaults. A tuning list alone must
    # never compile extra choices or start timers on an ordinary call.
    a = torch.ones([17, 39], device=device, dtype=torch.float16)
    b = torch.ones([39, 53], device=device, dtype=torch.float16)
    for data in [a, torch.ones([17, 41], device=device, dtype=a.dtype)[:, :39]]:
      count = len(compiled)
      timer.reset_mock()
      timer.side_effect = AssertionError("timing a defaulted call")
      launched.clear()
      expected = torch.full((17, 53), 39, device=device, dtype=a.dtype)
      torch.testing.assert_close(ops.matmul(data, b), expected)
      torch.testing.assert_close(ops.default_sizes(data, b), expected)
      assert len(compiled) == count + 1 and launched == [count, count]
      timer.assert_not_called()

      # An explicit placeholder measures both options. A changed pitch
      # needs its own winner. The fixed call must keep using its kernel.
      timer.side_effect = [1] * 10
      torch.testing.assert_close(ops.measured(data, b), expected)
      assert timer.call_count == (10 if device == "cuda" else 0)
      assert len(compiled) == count + (3 if device == "cuda" else 2)
      launched.clear()
      timer.side_effect = AssertionError("timing a cache hit")
      torch.testing.assert_close(ops.measured(data, b), expected)
      torch.testing.assert_close(ops.matmul(data, b), expected)
      assert launched == [count + 1, count]
    timer.side_effect = AssertionError("unexpected timing")
    torch.testing.assert_close(ops.explicit(a, b), expected)


with patch.object(tilelang, "compile", side_effect=observe):
  if device == "cuda":
    with torch.cuda.stream(torch.cuda.Stream()):
      check()
  else:
    check()
print("Tile parameters passed", device)
