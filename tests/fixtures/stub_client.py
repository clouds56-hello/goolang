"""The same module must work as a checked Python import and as compiled code."""
from pathlib import Path
from typing import Any, Iterable, Iterator, Mapping, Sequence, assert_type
import stub_exports as lib

assert_type(lib.LIMIT, int)
assert lib.LIMIT == 8
assert_type(lib.echo(2), Any)
assert_type(lib.keyword("hello", b"", 城市=True), str)
assert lib.keyword("hello", b"", 城市=True) == "hello"
assert_type(lib.ordinary(3), int)
assert_type(lib.positive(), int)
assert lib.positive() == 1
assert_type(lib.optional(None), str | None)
assert_type(lib.pair(1, "s", (2, 3), y=4), tuple[int, int])
assert lib.pair(1, "s", (2, 3), y=4) == (3, 7)
assert_type(lib.scalar(1.5, 2j, bytearray()), tuple[float, complex, bytearray])
assert_type(lib.nested({"k": [1]}), dict[str, list[int]])
assert_type(lib.paths([Path(".")]), list[Path])
assert_type(lib.rows([1, 2]), Iterable[int])
indexed = [3, 4]
assert_type(lib.indexed(indexed), Sequence[int])
assert lib.indexed(indexed) is indexed
assert_type(lib.next_items(iter([b""])), Iterator[bytes])
data = {"loss": 1.0}
assert_type(lib.live(data), Mapping[str, Any])
assert lib.live(data) is data
assert_type(lib.reveal(data), dict[Any, Any])
assert lib.reveal(data) is data
assert_type(lib.run(lambda n, name: n > 0 and name == "test", 4), bool)
calls: list[int] = []
lib.notify()
lib.notify(calls.append)
assert calls == [7]
try:
  lib.positive(-1)
except ValueError as error:
  assert str(error) == "not positive"
else:
  raise AssertionError("negative input must raise")
