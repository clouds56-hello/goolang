"""Inspect mask use and compare every seven-column padding pattern."""

from pathlib import Path
from unittest.mock import patch

import torch
from torch.nn import functional


def check_layouts(api, device, kv_heads=0):
  rfc = Path(__file__).resolve().parent.parent / "rfcs/0229-compact-rotary-attention.md"
  example = rfc.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
  exec(compile(example, str(rfc), "exec"), {})

  torch.manual_seed(821)
  dense = api.make_decoder(23, 16, 2, 2, 31, 7, kv_heads=kv_heads).to(device, torch.float64)
  compact = api.make_decoder(23, 16, 2, 2, 31, 7, True, kv_heads=kv_heads).to(device, torch.float64)
  compact.load_state_dict(dense.state_dict())
  seen = []
  handle = compact.tokens.register_forward_pre_hook(lambda owner, args: seen.append(args[0]))
  columns = torch.arange(7, device=device)
  right = columns < torch.arange(8, device=device)[:, None]
  patterns = (torch.arange(128, device=device)[:, None] & (1 << columns)) != 0
  for mask in [right[7:], right[:1], right, patterns]:
    ids = torch.randint(1, 23, (len(mask), 14), device=device)[:, ::2]
    ids.masked_fill_(~mask, 0)
    original = ids.clone(), mask.clone()
    dense.zero_grad(set_to_none=True)
    compact.zero_grad(set_to_none=True)
    seen.clear()
    with patch.object(functional, "scaled_dot_product_attention",
      wraps=functional.scaled_dot_product_attention) as calls:
      expected = dense(ids, mask)
      assert len(calls.call_args_list) == 2
      for call in calls.call_args_list:
        assert call.kwargs["attn_mask"].shape == (len(mask), 1, 7, 7)
      calls.reset_mock()
      with patch.object(torch, "eye", wraps=torch.eye) as eye, patch.object(
        torch, "ones", wraps=torch.ones) as ones:
        actual = compact(ids, mask)
        eye.assert_not_called()
        ones.assert_not_called()
      assert len(calls.call_args_list) == 2
      for call in calls.call_args_list:
        expected_args = {"is_causal": True}
        if kv_heads:
          expected_args["enable_gqa"] = True
        assert len(call.args) == 3 and call.kwargs == expected_args
    assert len(seen) == 1
    if mask is patterns:
      indices = mask.long().argsort(stable=True, descending=True)
      assert torch.equal(seen[0], ids.gather(1, indices))
    else:
      assert seen[0] is ids
    assert torch.equal(ids, original[0]) and torch.equal(mask, original[1])
    assert not actual[~mask].any()
    close = dict(atol=2e-12, rtol=2e-12)
    torch.testing.assert_close(actual, expected, **close)
    # Include nonzero upstream derivatives on every padded logit.
    upstream = torch.randn_like(expected)
    expected.backward(upstream)
    actual.backward(upstream)
    assert not compact.tokens.weight.grad[0].any()
    for name, param in compact.named_parameters():
      torch.testing.assert_close(param.grad, dense.get_parameter(name).grad, **close)
  handle.remove()
  print(device, kv_heads or 2, "KV heads, 128 padding patterns matched dense logits and gradients")
