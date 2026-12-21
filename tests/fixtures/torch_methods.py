from copy import deepcopy
from inspect import signature


class Residual(Block):
  def forward(self, x, scale=1.0):
    return super().forward(x, scale=scale) + x


torch.manual_seed(20)
assert tuple(signature(block.forward).parameters) == ("x", "scale")
assert tuple(signature(ops.forward).parameters) == ("model", "x", "scale")
assert ops.forward(block, x).equal(block(x))
assert Block.forward(block, x, scale=2.).equal(block(x, scale=2.))


def compare(module, scale, residual):
  reference = deepcopy(module)
  assert list(module.state_dict()) == ["proj.weight", "proj.bias"]
  assert list(dict(module.named_parameters())) == ["proj.weight", "proj.bias"]
  assert reference.forward.__self__ is reference
  assert module.forward.__self__ is module
  before = []
  after = []
  children = []
  hooks = [
    module.register_forward_pre_hook(lambda owner, args: before.append((owner, args[0]))),
    module.register_forward_hook(lambda owner, args, out: after.append((owner, out))),
    module.proj.register_forward_pre_hook(lambda child, args: children.append((child, args[0]))),
  ]
  data = torch.randn(3, 4, dtype=torch.float64, requires_grad=True)
  want_input = data.detach().clone().requires_grad_()
  y = module(data) if scale is None else module(data, scale=scale)
  want = reference.proj(want_input).tanh() * (1. if scale is None else scale)
  if residual:
    want = want + want_input
  assert len(before) == len(after) == len(children) == 1
  assert before[0][0] is after[0][0] is module
  assert before[0][1] is children[0][1] is data
  assert after[0][1] is y and children[0][0] is module.proj
  for hook in hooks:
    hook.remove()
  assert torch.equal(y, want)
  y.square().mean().backward()
  want.square().mean().backward()
  assert torch.equal(data.grad, want_input.grad)
  for p, expected in zip(module.parameters(), reference.parameters(), strict=True):
    assert p.grad is not None and torch.equal(p.grad, expected.grad)
  module.zero_grad(set_to_none=True)


a = Block(4).double()
b = Residual(4).double()
compare(a, None, False)
compare(b, 0.25, True)
a.proj = torch.nn.Linear(4, 4).double()
compare(a, 2., False)

for args in [(object(), x), (block, object()), (block, x, "1")]:
  try:
    ops.forward(*args)
  except TypeError:
    pass
  else:
    raise AssertionError("expected the written argument types to be checked")
