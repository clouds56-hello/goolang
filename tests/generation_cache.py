"""Check the live cache against a separate full-context PyTorch model."""

from copy import deepcopy
import gc
from unittest.mock import patch
import weakref

import torch
from torch.nn import functional

from transformer_reference import exact, predict, reference


def compare(api, model, control, prompt, count, kernel, reference_ids):
  kwargs = dict(max_new_tokens=count, temperature=0.8, top_k=7, seed=904)
  snapshot = prompt.clone()
  rows, width = prompt.shape
  context = control["positions"].num_embeddings
  expected = reference_ids(control, prompt, count, kernel, 0.8, 7, 904)
  greedy = reference_ids(control, prompt, count, kernel, 0., 0, 42)
  exact(greedy, api.generate(model, prompt, count, use_cache=True))
  exact(expected, api.generate(model, prompt, **kwargs))

  # Record the actual positions computed for each call and all returned scores.
  positions = []
  logits = []
  buffers = {}
  views = []
  original = functional.scaled_dot_product_attention
  layers = [model["layer"]] if "layer" in model else list(model["layers"])
  capacity = min(context, width + count - 1)
  cached = count > 1 and width < context

  def attention(q, k, v, *args, **options):
    if q.size(2) == 1 and k.size(2) > 1:
      assert not options.get("is_causal") and len(args) == 0
      assert k.size(2) == v.size(2) == width + len(logits) <= context
      for tensor in (k, v):
        storage = tensor.untyped_storage()
        assert storage.nbytes() == rows * capacity * layers[0].self_attn.embed_dim * tensor.element_size()
        buffers.setdefault(storage.data_ptr(), []).append(k.size(2))
        views.append(weakref.ref(tensor._base))
    return original(q, k, v, *args, **options)

  hooks = [
    model["positions"].register_forward_pre_hook(lambda m, args: positions.append(args[0].tolist())),
    model["head"].register_forward_hook(lambda m, args, scores: logits.append(scores.clone())),
  ]
  try:
    with patch.object(functional, "scaled_dot_product_attention", attention):
      actual = api.generate(model, prompt, use_cache=True, **kwargs)
  finally:
    for hook in hooks:
      hook.remove()
  exact(expected, actual)
  exact(snapshot, prompt)
  assert actual.data_ptr() != prompt.data_ptr()
  assert len(positions) == len(logits) == count
  assert len(buffers) == (2 * len(layers) if cached else 0)
  for steps in buffers.values():
    assert steps == list(range(width + 1, capacity + 1)), steps
  gc.collect()
  assert all(ref() is None for ref in views)
  with torch.no_grad():
    for i, value in enumerate(logits):
      end = width + i
      window = expected[:, max(0, end - context):end]
      full = predict(control, window, kernel)[:, -1]
      torch.testing.assert_close(value, full, rtol=3e-5, atol=3e-6)
      required = [end - 1] if cached and 0 < i and end <= context else list(range(window.size(1)))
      assert positions[i] == required, (positions[i], required)


def interrupted(api, model):
  model.train()
  model["head"].eval()
  for p in model.parameters():
    p.grad = torch.randn_like(p)
  state = deepcopy(model.state_dict())
  flags = [m.training for m in model.modules()]
  gradients = [(p.grad, p.grad.clone()) for p in model.parameters()]
  rng = torch.get_rng_state()
  prompt = torch.tensor([[2, 7, 1], [1, 2, 1]])
  expected = api.generate(model, prompt, 4)
  original = functional.scaled_dot_product_attention
  failure = LookupError("interrupted decoding")
  views = []

  def fail(q, k, v, *args, **options):
    assert not torch.is_grad_enabled() and not torch.is_autocast_enabled("cpu")
    assert not any(m.training for m in model.modules())
    if q.size(2) == 1 and k.size(2) > 1:
      views.append(weakref.ref(k._base))
      raise failure
    return original(q, k, v, *args, **options)

  with torch.autocast("cpu", dtype=torch.bfloat16):
    with patch.object(functional, "scaled_dot_product_attention", fail):
      try:
        api.generate(model, prompt, 4, use_cache=True)
      except LookupError as exc:
        assert exc is failure
        # Discard the caught traceback, which itself owns the failing views.
        exc.__traceback__ = None
      else:
        raise AssertionError("expected failure during cache reuse")
    assert torch.is_autocast_enabled("cpu")
    exact(expected, api.generate(model, prompt, 4, use_cache=True))
  gc.collect()
  assert len(views) == 1 and views[0]() is None
  exact(state, model.state_dict())
  exact(rng, torch.get_rng_state())
  assert flags == [m.training for m in model.modules()]
  for p, (grad, value) in zip(model.parameters(), gradients, strict=True):
    assert p.grad is grad
    exact(grad, value)


def check_cache(api, ops, reference_ids):
  for kernel in [False, True] if ops else [False]:
    for stacked in (False, True):
      config = dict(vocab_size=53, context=10, width=24, heads=3 if stacked else 4,
        layers=3 if stacked else 1, ff_width=49, tie_embeddings=stacked)
      torch.manual_seed(61)
      control = reference(kernel=kernel, **config).eval()
      model = api.create_kernel_transformer("cpu", ops, config) if kernel else api.create_transformer(options=config)
      model.load_state_dict(control.state_dict())
      api.set_activation_checkpointing(model, True)
      for mode in ["masked", "sdpa"]:
        api.set_attention(model, mode)
        for width, count in [(1, 0), (2, 1), (1, 4), (3, 8), (8, 6), (10, 3), (13, 4)]:
          prompt = torch.arange(3 * width * 2).view(3, -1).remainder(53)[:, ::2]
          compare(api, model, control, prompt, count, kernel, reference_ids)
          assert model.goo_attention == mode
        interrupted(api, model)
  print(api.__file__, "per-step logits, position resets, buffer reuse and cleanup passed", flush=True)
