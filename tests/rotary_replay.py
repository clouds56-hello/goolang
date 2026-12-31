"""Exercise autograd's non-reentrant replay of Goo callbacks."""

import gc
import weakref

import torch
from torch.nn import functional


def check_kernel_selection(api, device):
  model = api.make_decoder(89, width=32, heads=4, kv_heads=2, layers=2, ff_width=81,
    checkpoint_blocks=True, max_length=41).to(device)
  ids = torch.arange(34, device=device).reshape(2, 17)
  mask = (ids % 13 != 0).long()
  params = tuple(model.parameters())
  state = list(model.state_dict())
  config = model.config.copy()
  expected = model(ids)
  grads = torch.autograd.grad(expected.square().mean(), params)
  calls = []

  def attention(q, k, v, causal):
    assert causal and q.size(1) == 4 and k.size(1) == v.size(1) == 2
    calls.append("attention")
    return functional.scaled_dot_product_attention(q, k, v, is_causal=True, enable_gqa=True)

  class Gate(torch.nn.Module):
    def forward(self, x, up):
      calls.append("gate")
      return functional.silu(x) * up

  gate = Gate()
  api.set_kernels(model, attention=attention, swiglu=gate)
  assert list(model.state_dict()) == state and model.config == config
  assert gate not in model.modules()
  assert all(a is b for a, b in zip(params, model.parameters(), strict=True))
  # A rejected replacement preserves both live callbacks.
  for options, name in [({"attention": 42}, "attention"), ({"swiglu": False}, "swiglu")]:
    try:
      api.set_kernels(model, **options)
    except ValueError as error:
      assert name in str(error)
    else:
      raise AssertionError(options)
  actual = model(ids)
  assert calls == ["attention", "gate"] * 2
  api.set_kernels(model)
  torch.testing.assert_close(actual, expected)
  replay = torch.autograd.grad(actual.square().mean(), params)
  torch.testing.assert_close(replay, grads)
  assert calls == ["attention", "gate"] * 4

  calls.clear()
  with torch.no_grad():
    baseline = model(ids, mask)
    tokens = api.generate(model, ids, max_new_tokens=3)
    assert not calls
    api.set_kernels(model, attention, gate)
    torch.testing.assert_close(model(ids, mask), baseline)
    assert calls == ["gate", "gate"]
    calls.clear()
    assert torch.equal(tokens, api.generate(model, ids, max_new_tokens=3))
    assert calls == ["attention", "gate"] * 2 + ["gate"] * 4


def check_replay(api, device):
  check_kernel_selection(api, device)
  options = dict(vocab_size=89, width=32, heads=4, layers=4, ff_width=81, max_length=41)
  ids = torch.arange(80, device=device).reshape(2, 40)
  mask = (ids % 13 != 0).long()

  def make(enabled):
    torch.manual_seed(880)
    return api.make_decoder(**options, checkpoint_blocks=enabled).to(device)

  def run(enabled, frozen, training=True):
    model = make(enabled).train(training)
    model.tokens.weight.requires_grad_(not frozen)
    assert model.config == options
    history = [[] for _ in model.blocks]

    def randomize(index):
      def call(module, inputs, result):
        # Consume both CPU and device draws. Replay must reproduce each
        # factor without moving the caller's RNG streams.
        noise = torch.rand((), device="cpu").to(device) + torch.rand_like(result)
        history[index].append(noise)
        return result * noise
      return call

    for i, block in enumerate(model.blocks):
      block.q_proj.register_forward_hook(randomize(i))

    parameters = tuple(p for p in model.parameters() if p.requires_grad)
    weights = {p.untyped_storage().data_ptr() for p in model.parameters()}
    saved = {}

    def pack(value):
      storage = value.untyped_storage()
      pointer = storage.data_ptr()
      if pointer not in weights:
        saved[pointer] = storage.nbytes()
      return value.detach()

    with torch.autograd.graph.saved_tensors_hooks(pack, lambda value: value):
      scores = model(ids, mask)
    assert all(len(events) == 1 for events in history)
    # Frozen inputs must still produce a gradient for every trainable weight.
    gradients = torch.autograd.grad(scores.square().mean(), parameters)
    for events in history:
      if enabled and training:
        assert len(events) == 2 and torch.equal(events[0], events[1])
      else:
        assert len(events) == 1
    cpu = torch.get_rng_state()
    local = torch.cuda.get_rng_state() if device == "cuda" else cpu
    return (scores.detach(), gradients, cpu, local), sum(saved.values())

  for frozen, training in [(False, True), (True, True), (False, False)]:
    reference, normal = run(False, frozen, training)
    replay, retained = run(True, frozen, training)
    torch.testing.assert_close(replay, reference, rtol=0, atol=0)
    if training:
      assert 0 < retained < normal, (retained, normal)
    else:
      assert retained == normal
    print(device, "training", training, "frozen inputs", frozen,
      "bytes of unique nonparameter storage saved by autograd", normal, "->", retained)

  model = make(True)
  with torch.no_grad():
    reference = model(ids, mask)
  with torch.inference_mode():
    assert torch.equal(model(ids, mask), reference)
    with torch.enable_grad():
      assert torch.equal(model(ids, mask), reference)
  failure = LookupError("error in replay")
  calls = []

  def fail_on_repeat(module, inputs):
    calls.append(1)
    if len(calls) > 1:
      raise failure

  hook = model.blocks[-1].q_proj.register_forward_pre_hook(fail_on_repeat)
  try:
    model(ids, mask).sum().backward()
  except LookupError as exc:
    assert exc is failure
  else:
    raise AssertionError("backward did not propagate a replay error")
  hook.remove()
  failure.__traceback__ = None
  model.zero_grad(set_to_none=True)
  model(ids, mask).sum().backward()
  assert all(p.grad is not None for p in model.parameters())

  # Keep the graph alive past the lifetime of its nn.Module. Releasing
  # the last output after backward must also release the layer callbacks.
  output = model(ids, mask)
  owner, child = weakref.ref(model), weakref.ref(model.blocks[0])
  del model
  gc.collect()
  assert owner() is None and child() is not None
  output.sum().backward()
  del output
  gc.collect()
  assert child() is None
