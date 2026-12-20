"""Check publication, memory lifetime and Python reload of exported decoders."""

import json
from pathlib import Path
from unittest.mock import patch
import weakref

import safetensors.torch
import torch
from transformers import LlamaForCausalLM


def rejected(api, model, path, text, limit=4096):
  try:
    api.save_llama_dir(model, path, max_shard_bytes=limit)
  except ValueError as error:
    assert text in str(error), (text, str(error))
    return
  raise AssertionError(f"expected export failure mentioning {text}")


def check_layout(path, weights, tied, limit):
  config = json.loads((path / "config.json").read_text())
  assert config["bos_token_id"] is None and config["eos_token_id"] is None
  assert config["pad_token_id"] == 3 and config["tie_word_embeddings"] == tied
  assert not {"compact_attention", "checkpoint_blocks", "lora_rank"} & config.keys()
  assert path.stat().st_mode & 0o777 == 0o700
  assert all(p.stat().st_mode & 0o777 == 0o600 for p in path.iterdir())
  expected = {key: value for key, value in weights.items() if key != "lm_head.weight" or not tied}
  files = sorted(path.glob("*.safetensors"))
  manifest = path / "model.safetensors.index.json"
  if len(files) == 1:
    assert files[0].name == "model.safetensors" and not manifest.exists()
  else:
    index = json.loads(manifest.read_text())
    assert index["weight_map"].keys() == expected.keys()
    assert index["metadata"] == dict(total_size=sum(t.nbytes for t in expected.values()),
      total_parameters=sum(t.numel() for t in expected.values()))
  contents = {}
  for i, file in enumerate(files, 1):
    if len(files) > 1:
      assert file.name == f"model-{i:05d}-of-{len(files):05d}.safetensors"
    group = safetensors.torch.load_file(file)
    assert len(group) == 1 or sum(t.nbytes for t in group.values()) <= limit
    assert not contents.keys() & group.keys()
    if len(files) > 1:
      assert all(index["weight_map"][k] == file.name for k in group)
    contents.update(group)
  torch.testing.assert_close(contents, expected, atol=0, rtol=0)
  return len(files)


def compare(api, device, folder, dtype, tied, limit):
  torch.manual_seed(722)
  model = api.make_decoder(83, 48, 4, 2, 65, 64, compact_attention=True, kv_heads=2,
    checkpoint_blocks=True, tie_embeddings=tied, rms_norm_eps=3e-6, rope_theta=50000.0, padding_idx=3)
  api.move_decoder(model.to(dtype), device)
  ids = torch.randint(1, 83, (2, 13), device=device)
  model(ids).float().square().mean().backward()
  model.blocks[0].eval()
  modes = [m.training for m in model.modules()]
  grads = [p.grad.clone() for p in model.parameters()]
  weights = {k: v.cpu() for k, v in api.llama_state_dict(model).items()}
  cpu_rng = torch.get_rng_state()
  if device == "cuda":
    gpu_rng = torch.cuda.get_rng_state()
  real_save = safetensors.torch.save_file
  pending = []

  def save(state, file, **kwargs):
    assert all(ref() is None for ref in pending), "previous shard retained"
    assert all(value.device.type == "cpu" and value.is_contiguous() for value in state.values())
    assert not folder.exists()
    pending.extend(weakref.ref(value) for value in state.values())
    return real_save(state, file, **kwargs)

  with patch.object(safetensors.torch, "save_file", save), torch.inference_mode(), torch.autocast(device):
    if limit is None:
      assert api.save_llama_dir(model, str(folder)) is None
      limit = 5000000000
    else:
      assert api.save_llama_dir(model, folder, max_shard_bytes=limit) is None
  assert pending and all(ref() is None for ref in pending)
  assert modes == [m.training for m in model.modules()]
  torch.testing.assert_close(grads, [p.grad for p in model.parameters()], rtol=0, atol=0)
  assert torch.equal(cpu_rng, torch.get_rng_state())
  if device == "cuda":
    assert torch.equal(gpu_rng, torch.cuda.get_rng_state())
  count = check_layout(folder, weights, tied, limit)
  restored = api.from_llama_dir(folder)
  torch.testing.assert_close(restored.state_dict(), model.state_dict(), check_device=False, atol=0, rtol=0)
  source, info = LlamaForCausalLM.from_pretrained(folder, local_files_only=True, dtype="auto",
    attn_implementation="eager", output_loading_info=True)
  for key in ["missing_keys", "unexpected_keys", "mismatched_keys", "error_msgs"]:
    assert not info.get(key), (key, info)
  assert (source.model.embed_tokens.weight is source.lm_head.weight) == tied
  assert source.model.embed_tokens.weight.dtype == dtype
  torch.testing.assert_close(source.state_dict(), weights, rtol=0, atol=0)
  with torch.no_grad():
    source.eval().to(device)
    scores = source(input_ids=ids, use_cache=False).logits
    local = model(ids)
    tol = {torch.float32: 1e-5, torch.bfloat16: 0.02, torch.float16: 0.003}[dtype]
    torch.testing.assert_close(local, scores, atol=tol, rtol=tol)
    worst = float((scores - local).abs().max())
    if dtype == torch.float32:
      expected = ids
      for _ in range(6):
        logits = source(input_ids=expected, use_cache=False).logits
        expected = torch.cat((expected, logits[:, -1].argmax(-1, keepdim=True)), dim=1)
      for cache in (True, False):
        assert torch.equal(api.generate(model, ids, max_new_tokens=6, use_cache=cache), expected)
  print(device, dtype, "export", count, "files, tied", tied, "maximum logit error", worst)


def failures(api, folder):
  folder.mkdir()
  model = api.make_decoder(83, tie_embeddings=True)
  occupied = folder / "empty"
  occupied.mkdir()
  existing = folder / "file"
  existing.write_bytes(b"keep")
  link = folder / "broken"
  link.symlink_to(folder / "absent")
  for path in [folder, occupied, existing, link, folder / "missing" / "nested", ""]:
    rejected(api, model, path, "new model directory")
  assert not list(occupied.iterdir()) and existing.read_bytes() == b"keep" and link.is_symlink()
  expected = set(folder.iterdir())
  output = folder / "failed"
  for limit in [0, -5]:
    rejected(api, model, output, "positive", limit)
  count = 0
  real = safetensors.torch.save_file

  def interrupted(tensors, path, **options):
    nonlocal count
    count += 1
    if count == 3:
      path.write_bytes(b"incomplete")
      raise OSError("interrupted after two shards")
    return real(tensors, path, **options)

  with patch.object(safetensors.torch, "save_file", interrupted):
    rejected(api, model, output, "interrupted after two shards")
  assert count == 3 and set(folder.iterdir()) == expected
  with patch.object(Path, "rename", side_effect=OSError("publication interrupted")):
    rejected(api, model, output, "publication interrupted")
  assert set(folder.iterdir()) == expected
  rejected(api, model.double(), output, "FP32")
  model.float()
  with torch.no_grad():
    model.norm.weight.zero_()
    model.norm.weight[-1] = float("inf")
    rejected(api, model, output, "norm.weight")
    model.norm.weight.fill_(1)
  model.head.weight = torch.nn.Parameter(model.head.weight.detach().clone())
  rejected(api, model, output, "move_decoder")
  api.move_decoder(model, "cpu")
  api.add_lora(model, 4)
  rejected(api, model, output, "merge_lora")
  assert set(folder.iterdir()) == expected
  print("directory export errors, interrupted shard writes, final rename and existing files passed")


def check_export(api, device, root):
  rfc = Path(__file__).resolve().parents[1] / "rfcs/0247-llama-directory-export.md"
  example = rfc.read_text(encoding="utf-8").split("```python\n")[1].split("```")[0]
  exec(compile(example, str(rfc), "exec"), {})
  for i, (dtype, tied, limit) in enumerate([
    (torch.float32, False, None), (torch.float32, True, 16384), (torch.float32, False, 1),
    (torch.float16, True, 8192), (torch.bfloat16, False, 8192),
  ]):
    if device == "cuda" and dtype == torch.bfloat16 and not torch.cuda.is_bf16_supported():
      continue
    compare(api, device, root / f"export-{i}", dtype, tied, limit)
  failures(api, root / "failures")
