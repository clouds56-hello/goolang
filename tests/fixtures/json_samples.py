"""Emit input and compact reference separated by one literal tab."""
import json
import random
import sys

rng = random.Random(160)
alphabet = ['"', '\\', '/', '\0', '\n', ' ', '\r', '\t', '\b', '\f', 'é',
  '🌊', '海', 'e\u0301', '\u2028', '\u2029', '🙂', '\ufffd', '\U0010ffff']

def text():
  return ''.join(rng.choice(alphabet) for _ in range(rng.randrange(10)))

def value(depth):
  tag = rng.randrange(8 if depth else 5)
  if tag == 0:
    return None
  if tag == 1:
    return bool(rng.randrange(2))
  if tag == 2:
    return rng.randrange(-(10 ** 80), 10 ** 80)
  if tag == 3:
    return rng.uniform(-1.0, 1.0) * 10.0 ** rng.randrange(-307, 309)
  if tag == 4:
    return text()
  if tag == 5:
    return [value(depth - 1) for _ in range(rng.randrange(6))]
  return {text(): value(depth - 1) for _ in range(rng.randrange(5))}

def emit(doc):
  expected = json.dumps(json.loads(doc), ensure_ascii=False, separators=(',', ':'), allow_nan=False)
  sys.stdout.buffer.write((doc + '\t' + expected + '\n').encode('utf-8'))

for doc in [
  '{"a":1,"z":2,"\\u0061":3}', '[]', '{}', '-0', '-0.0', '1.025E+003',
  '0.00001', '1e15', '1e16', '5e-324', '1.7976931348623157e308',
  str(10 ** 4299 + 69), '"\\ud800\\udc00\\udbff\\udfff"',
  json.dumps(''.join(map(chr, range(256)))), json.dumps(list(range(1025))),
]:
  emit(doc)
for i in range(512):
  emit(json.dumps(value(4), ensure_ascii=i % 2 == 0, allow_nan=False))
