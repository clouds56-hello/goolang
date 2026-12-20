"""Compare portable pair merges to an independent byte-level encoder."""

from collections import Counter
from itertools import pairwise
from pathlib import Path
import random
import struct
import sys

if len(sys.argv) > 1 and not sys.argv[1].startswith("--"):
  sys.path.insert(0, str(Path(sys.argv[1]).resolve()))
import goo_bpe as bpe


def merge(ids, pair, value):
  result = []
  offset = 0
  while offset < len(ids):
    if tuple(ids[offset:offset + 2]) == pair:
      result.append(value)
      offset += 2
    else:
      result.append(ids[offset])
      offset += 1
  return result


def fit(data, limit):
  rules = []
  ids = list(data)
  while len(rules) + 256 < limit:
    counts = Counter(pairwise(ids))
    if not counts or max(counts.values()) < 2:
      break
    pair = min(counts, key=lambda key: (-counts[key], key))
    ids = merge(ids, pair, 256 + len(rules))
    rules.append(pair)
  return rules, ids


def apply(data, rules):
  ids = list(data)
  for value, pair in enumerate(rules, 256):
    ids = merge(ids, pair, value)
  return ids


def serialize(rules):
  return b"GBPE\x01" + b"".join(struct.pack("<HH", *pair) for pair in rules)


def reject(call, kind=ValueError, fragment=None):
  try:
    call()
  except kind as error:
    if fragment:
      assert fragment in str(error), str(error)
    return
  raise AssertionError(f"expected {kind}")


def compare(data, limit, held_out):
  rules, encoded = fit(data, limit)
  vocab = bpe.train(data, limit=limit)
  assert vocab == serialize(rules)
  assert bpe.vocab_size(vocab) == 256 + len(rules)
  assert bpe.encode(data, vocab) == encoded
  parts = [b"", data, held_out, b"", data, b"\0", b""]
  assert bpe.encode_batch(parts=parts, vocab=vocab) == [apply(item, rules) for item in parts]
  assert bpe.decode(encoded, vocab) == data
  unseen = bpe.encode(data=held_out, vocab=vocab)
  assert unseen == apply(held_out, rules)
  assert bpe.decode(ids=unseen, vocab=vocab) == held_out
  pieces = [bytes([x]) for x in range(256)]
  for a, b in rules:
    pieces.append(pieces[a] + pieces[b])
  assert bpe.decode(list(range(len(pieces))), vocab) == b"".join(pieces)


def cases():
  octets = bytes(range(256))
  values = [
    b"", b"\xff", b"aba", b"a" * 67, b"ab" * 64, b"abababa", b"zyzyabab",
    b"\r\n\x00\x81\xff" * 8, "🦀 goo 海 goo e\u0301 é \x00".encode() * 6, octets * 3,
  ]
  for index, data in enumerate(values):
    for n in [256, 257, 280]:
      compare(data, n, values[index - 1])
    assert bpe.train(data) == bpe.train(data, 512)
  rng = random.Random(3021)
  for _ in range(48):
    alpha = rng.randbytes(rng.randint(1, 16))
    data = bytes(rng.choices(alpha, k=rng.randint(0, 180)))
    held_out = bytes(rng.choices(alpha + b"\xff\x00", k=64))
    compare(data, rng.randint(256, 296), held_out)


def check_stream(data, rules, chunks, final_read):
  pos = 0
  output = []
  state = b""
  vocab = serialize(rules)
  reference = apply(data, rules)
  for length in chunks:
    chunk = data[pos:pos + length]
    ids, after = bpe.encode_chunk(chunk, vocab, state)
    packed, state = bpe.encode_packed_chunk(chunk, vocab, state)
    assert packed == struct.pack(f"<{len(ids)}H", *ids) and state == after
    assert ids == reference[len(output):len(output) + len(ids)]
    output.extend(ids)
    pos += len(chunk)
    if state:
      assert state.startswith(vocab)
      assert len(state) == len(vocab) + (len(rules) + 7) // 8
  if not final_read:
    ids, state = bpe.encode_chunk(data[pos:], vocab, state)
    output.extend(ids)
    pos = len(data)
  packed, cleared = bpe.encode_packed_chunk(data[pos:], vocab, state=state, final=True)
  ids, state = bpe.encode_chunk(data[pos:], vocab=vocab, state=state, final=True)
  assert packed == struct.pack(f"<{len(ids)}H", *ids) and cleared == state
  assert output + ids == reference
  assert state == b""


def streaming():
  rng = random.Random(65280)
  for i in range(100):
    alphabet = rng.randbytes(rng.randrange(1, 17))
    train = bytes(rng.choices(alphabet, k=rng.randrange(64, 384)))
    rules, _ = fit(train, rng.randrange(256, 304))
    data = train + bytes(rng.choices(alphabet + b"\xff\x00", k=53))
    check_stream(data, rules, [rng.randrange(20) for _ in range(20)], bool(i % 2))
  for data in [b"", b"a" * 35, b"ababab" * 6, "A\x00🦀海é".encode() * 3]:
    rules, _ = fit(data * 4, 280)
    for cut in range(len(data) + 1):
      check_stream(data, rules, [cut, 0], True)
    check_stream(data, rules, [1] * len(data), False)

  # An unfinished chain with bits 0 through 16 set, split across bytes.
  rules = [(97, 97)] + [(value, value) for value in range(256, 272)]
  vocab = serialize(rules)
  ids, state = bpe.encode_chunk(b"a" * (2**17 - 1), vocab)
  assert ids == [] and state == vocab + b"\xff\xff\x01"
  assert bpe.encode_chunk(b"a", vocab, state, True) == ([272], b"")
  assert bpe.encode_chunk(b"", vocab, state, True) == (list(range(271, 255, -1)) + [97], b"")
  assert bpe.encode_chunk(b"", vocab, state) == ([], state)
  assert bpe.encode_chunk(b"a" * 262144, vocab, final=True) == ([272, 272], b"")
  reject(lambda: bpe.encode_chunk(b"a" * 262145, vocab), fragment="256 KiB")
  for data in [b"X" * 1025, bytes(range(256)) * 4, bytes(262144)]:
    packed, cleared = bpe.encode_packed_chunk(data, vocab, final=True)
    expected = bpe.encode(data, vocab)
    assert cleared == b"" and packed == struct.pack(f"<{len(expected)}H", *expected)
  reject(lambda: bpe.encode_packed_chunk(bytes(262145), vocab), fragment="256 KiB")
  for invalid in [vocab, state[:-1], state + b"\x00", state[:-1] + b"\x02"]:
    reject(lambda: bpe.encode_chunk(b"", vocab, invalid), fragment="state")
    reject(lambda: bpe.encode_packed_chunk(b"", vocab, invalid), fragment="state")
  other = serialize([(98, 98)] + rules[1:])
  reject(lambda: bpe.encode_chunk(b"a", other, state, final=True), fragment="vocabulary")
  reject(lambda: bpe.encode_chunk(b"", b"broken"), fragment="GBPE")
  reject(lambda: bpe.encode_chunk(b"a", vocab, final=1), TypeError)
  reject(lambda: bpe.encode_chunk(b"a", vocab, []), TypeError)


def invalid():
  reject(lambda: bpe.encode_batch([], b"bad"))
  reject(lambda: bpe.encode_batch([b""] * 8193, serialize([])))
  reject(lambda: bpe.encode_batch([b"a" * 1024] * 2049, serialize([])), fragment="2 MiB")
  reject(lambda: bpe.encode_batch([b"a", "b"], serialize([])), TypeError)
  assert bpe.encode_batch([b""] * 8192, serialize([])) == [[]] * 8192
  base = serialize([])
  for vocab in [
    b"", b"GBPE", b"GBPE\x00", b"OTHER", base + b"x", base + b"xx", base + b"xxx",
    serialize([(0, 256)]), serialize([(65535, 1)]), serialize([(97, 98), (257, 0)]),
    serialize([(1, 2), (3, 4), (1, 2)]), base + bytes(4 * 65281),
  ]:
    reject(lambda: bpe.encode(b"", vocab))
    reject(lambda: bpe.decode([], vocab))
    reject(lambda: bpe.vocab_size(vocab))
  for limit in [-1, 255, 65537, 2**128 + 260]:
    reject(lambda: bpe.train(b"abc", limit))
  for value in [-1, 256, 2**32 + 1, 2**128 + 7]:
    reject(lambda: bpe.decode([1, value], base), fragment=str(value))
  for bad in [None, 1.0, True, False, "1", b"1"]:
    reject(lambda: bpe.decode([1, bad], base), TypeError)
  reject(lambda: bpe.decode((97,), base), TypeError)
  reject(lambda: bpe.train(b"foo", True), TypeError)
  assert bpe.decode([255], base) == b"\xff"


def limits():
  maximum = serialize([(i, j) for i in range(255) for j in range(256)])
  assert bpe.vocab_size(maximum) == 65536
  assert bpe.encode_batch([b"\xfe", b"\xff", b"\xfe\xff"], maximum) == [[254], [255], [65535]]
  assert bpe.encode_batch([b"a" * 1024] * 2048, serialize([(97, 97)])) == [[256] * 512] * 2048
  assert bpe.encode(b"\xfe\xff", maximum) == [65535]
  assert bpe.decode([65535], maximum) == b"\xfe\xff"
  ids, state = bpe.encode_chunk(b"\xfe", maximum)
  assert ids == [] and len(state) == len(maximum) + 8160
  assert bpe.encode_chunk(b"\xff", maximum, state, True) == ([65535], b"")
  assert bpe.encode_packed_chunk(b"\xff", maximum, state, True) == (b"\xff\xff", b"")
  # This left-leaning chain is as deep as the file format permits.
  chain = serialize([(97, 97)] + [(i, 97) for i in range(256, 65535)])
  assert bpe.decode([65535], chain) == b"a" * 65281
  long = bytes(2097153)
  reject(lambda: bpe.train(long), fragment="2 MiB")
  reject(lambda: bpe.encode(long, serialize([])), fragment="2 MiB")
  reject(lambda: bpe.decode([0] * len(long), serialize([])), fragment="2097152")
  # Expanding the last rule in full would produce 2**65 bytes.
  doubling = serialize([(0, 0)] + [(n, n) for n in range(256, 320)])
  reject(lambda: bpe.decode([320], doubling), fragment="2 MiB")


if __name__ == "__main__":
  if "--installed" in sys.argv:
    assert Path(bpe.__file__).is_relative_to(sys.prefix)
  cases()
  streaming()
  invalid()
  if "--limits" in sys.argv:
    limits()
  print(sys.version.split()[0], bpe.__file__, "reference, unseen bytes, validation and round trips passed")
