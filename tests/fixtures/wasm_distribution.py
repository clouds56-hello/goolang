"""Run the same installed bytecode on hosts with either byte order."""

import sys


if len(sys.argv) > 1:
  sys.path.insert(0, sys.argv[1])
import packet


assert packet.score([9, 40]) == 42
rows = [
  (-0x12345678, -(2**1200 + 345), -12.375, 4.25 - 8.5j, "ñ中\x00", b"\x00\xff"),
  (0x10203040, 2**141 + 123, 2.0, 5 + 3j, "a", b"ab"),
]
for i, row in enumerate(rows):
  key, total, weight, phase, label, data = row
  expected = (key + 1, total + 123456, weight * 2.5, phase * 2, label + "☄", data + b"!")
  assert packet.update(row) == expected
  assert packet.take(rows, i) == expected
try:
  packet.take(rows, 9)
  assert False
except RuntimeError as error:
  assert "Goo Wasm" in str(error)
assert packet.score([7, 40]) == 42
print(sys.byteorder)
