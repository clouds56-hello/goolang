"""Compare live reads and optional reporting on the original module."""

import torch
import client


class Traced(torch.nn.Module):
  reads = 0

  def named_parameters(self, *args, **kwargs):
    self.reads += 1
    return super().named_parameters(*args, **kwargs)


def check(dtype):
  p = torch.nn.Parameter(torch.arange(12, dtype=dtype).reshape(4, 3))
  model = Traced()
  model.weight = model.tied = p
  model.unused = torch.nn.Parameter(torch.ones(1, dtype=dtype))
  model.frozen = torch.nn.Parameter(torch.ones(1, dtype=dtype), requires_grad=False)
  try:
    client.gradient_elements(model, False)
  except TypeError:
    pass
  else:
    raise AssertionError("accepted a non-callable reporter")
  assert model.reads == 0

  p.square().sum().backward()
  trainable, count, grad = client.gradient(p)
  assert trainable is True and count == p.numel() and grad is p.grad
  torch.testing.assert_close(grad, 2 * p, rtol=0, atol=0)
  before = client.gradients(model)
  assert before[0][:2] == ("weight", True) and before[0][2] is grad
  assert before[1:] == [("unused", True, None), ("frozen", False, None)]
  assert client.gradient_elements(model) == client.gradient_elements(model, None) == 12
  assert model.reads == 3

  replacement = torch.ones(3, 4, dtype=dtype).t()
  p.grad = replacement
  assert client.gradient(p)[2] is replacement
  assert client.gradients(model)[0][2] is replacement and before[0][2] is grad
  seen = []

  def report(name, value):
    seen.append((name, value))
    if name == "weight":
      assert value is replacement
      assert client.gradient_elements(model) == 12
      # The next parameter must be read after the callback returns.
      model.unused.grad = torch.ones_like(model.unused)
    return "ignored"

  assert client.gradient_elements(model, report=report) == 13
  assert [name for name, _ in seen] == ["weight", "unused"]
  assert seen[1][1] is model.unused.grad

  failure = RuntimeError("reporter")
  calls = []

  def stop(name, value):
    calls.append(name)
    raise failure

  try:
    client.gradient_elements(model, stop)
  except RuntimeError as error:
    assert error is failure
  else:
    raise AssertionError("lost a reporter exception")
  assert calls == ["weight"]
  assert client.gradient_elements(model) == 13

  model.zero_grad(set_to_none=True)
  p.requires_grad_(False)
  assert client.gradient(p) == (False, 0, None)
  assert client.gradients(model)[0] == ("weight", False, None)
  assert client.gradient_elements(model, stop) == 0
  assert calls == ["weight"]


for dtype in (torch.float32, torch.float64):
  check(dtype)
