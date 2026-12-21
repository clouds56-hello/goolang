"""Compare the playground listing to the matching CPython disassembler."""

import dis
import json
import marshal
from pathlib import Path
import sys
from types import CodeType

minor = sys.version_info.minor
assert sys.version_info.major == 3 and minor in (12, 13, 14)
files = sorted(Path.cwd().glob(f"*_{minor}.json"))
assert files
instructions = 0
for file in files:
  module = marshal.loads(file.with_suffix(".pyc").read_bytes()[16:])
  codes = [code for code in module.co_consts if isinstance(code, CodeType)]
  for listing in json.loads(file.read_text(encoding="utf-8")):
    name = listing["name"]
    compiled = next(code for code in codes
      if code.co_name == name and len(code.co_code) == listing["bytes"])
    codes.remove(compiled)
    rows = listing["body"].splitlines()
    for row, op in zip(rows, dis.get_instructions(compiled), strict=True):
      offset, mnemonic, arg, *_ = row.split()
      actual = int(offset), mnemonic, int(arg)
      expected = op.offset, op.opname, op.arg or 0
      assert actual == expected, (file.name, name, actual, expected)
      instructions += 1

print(f"CPython 3.{minor} matched {instructions} instructions in {len(files)} modules.")
