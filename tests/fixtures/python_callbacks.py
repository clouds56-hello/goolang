"""Keep callbacks after Goo returns. Exercise both collectors and nested calls."""

from concurrent.futures import ThreadPoolExecutor
from contextlib import suppress
import gc
import importlib.util
import sys
import weakref

spec = importlib.util.spec_from_file_location("callbacks", sys.argv[1])
api = importlib.util.module_from_spec(spec)
spec.loader.exec_module(api)


def fails(kind, f, *args, **kwargs):
  try:
    f(*args, **kwargs)
  except kind as error:
    return str(error)
  raise AssertionError((kind, f))


add = api.addition()
assert add(3, 4) == 7
assert add(2 ** 31 - 1, 1) == -(2 ** 31)
fails(TypeError, add, 1)
fails(TypeError, add, 1, 2, 3)
fails(TypeError, add, 1, y=2)
fails(TypeError, add, 1, **{"$2": 2})
# A caller can retry without an unsupported option, as Polars does when
# it supplies return_dtype to a function used by map_batches.
for function, args in [(add, (1, 2)), (api.addition, ())]:
  message = fails(TypeError, function, *args, return_dtype=int)
  assert "unexpected keyword argument 'return_dtype'" in message, message
assert "argument 2" in fails(TypeError, add, 1, True)
assert "argument 1" in fails(TypeError, add, 1.0, 0)
fails(OverflowError, add, 2 ** 31, 1)
fails(OverflowError, add, -(2 ** 64), 1)
assert add(1, 2) == 3
assert list(api.stream(42)) == [43, 44, 45]
score = api.score(1 << 90)
assert [score(i) for i in range(3)] == [(1 << 90) + n for n in [7, 12, 18]]
assert api.make_pair(3)(4)(5) == 12
assert sys.exception() is None


class IntChild(int):
  def __int__(self):
    raise AssertionError("unexpected conversion")


for kind, value, wrong in [
  ("bool", True, 1), ("none", None, False),
  ("integer", -(2 ** 512), IntChild(1)), ("float", -0.25, 1),
  ("complex", -2+5j, 3.0), ("text", "a\x00🌍", b"a"),
  ("bytes", b"a\x00\xff", bytearray()), ("array", bytearray(b"x"), b"x"),
]:
  callback = getattr(api, "strict_" + kind)()
  got = callback(value)
  assert type(got) is type(value) and got == value
  if kind == "array":
    assert got is not value
  assert "argument 1" in fails(TypeError, callback, wrong)
  assert callback(value) == value
fails(UnicodeEncodeError, api.strict_text(), "\udfff")
fails(OverflowError, api.strict_bytes(), b"x" * ((1 << 24) + 1))
fails(OverflowError, api.strict_integer(), 1 << (8 << 24))
get = api.snapshot(bytearray(b"abc"))
changed = get()
changed[0] = 0
assert get() == b"abc"
assert get() is not get()


class Box:
  pass


token = Box()
held = api.hold(token)
assert held() is token
token.content = [42]
assert held().content == [42]
calls = []
observe = api.observed(calls.append)
assert observe(token) is None
assert calls == [token]
keep = api.many(token)
gc.collect()
assert [f() for f in keep] == [(token, i) for i in range(300)]


def reenter(x):
  return api.score(x)(1) + score(2)


nested = api.apply(reenter)
assert nested(5) == 17 + (1 << 90) + 18
failure = LookupError("expected")


def broken(x):
  if x < 0:
    raise failure
  return x


wrapped = api.apply(broken)
caught_callback = api.capture_failure(wrapped)
assert caught_callback(-1) is failure
assert caught_callback(8) == 8
assert caught_callback(-1) is failure
assert sys.exception() is None
active = api.active()
try:
  raise KeyError("caller")
except KeyError as caller:
  assert active() is caller
  try:
    wrapped(-1)
  except LookupError as caught:
    assert caught is failure
    assert caught.__context__ is caller
  else:
    raise AssertionError("callback swallowed a Python exception")
  assert sys.exception() is caller
  assert wrapped(7) == 7
assert active() is None
assert api.surround(suppress(LookupError), broken)(-1) == -1
fails(LookupError, api.surround(suppress(ValueError), broken), -1)
assert wrapped(6) == 6


def recursive(n):
  if n == 0:
    return score(0)
  return again(n - 1) + 1


again = api.apply(recursive)
assert again(20) == (1 << 90) + 27
fails(RecursionError, again, 10000)
assert again(5) == (1 << 90) + 12


def threaded(i):
  assert held() is token
  assert keep[i % 300]() == (token, i % 300)
  assert wrapped(i) == i
  fails(LookupError, wrapped, -1)
  return nested(i)


with ThreadPoolExecutor(max_workers=4) as pool:
  results = list(pool.map(threaded, range(500)))
  escaped = pool.submit(api.score, 25).result()
assert escaped(1) == 37
assert results == [i + 30 + (1 << 90) for i in range(500)]


def cycle():
  obj = Box()
  obj.callback = api.hold(obj)
  assert obj.callback() is obj
  return weakref.ref(obj)


refs = [cycle() for _ in range(250)]
gc.collect()
assert not any(ref() is not None for ref in refs)
obj = Box()
ref = weakref.ref(obj)
callback = api.hold(obj)
del obj
gc.collect()
assert callback() is ref()
del callback
gc.collect()
assert ref() is None
assert held() is token

# Repeated references and a Python finalizer that calls back into Goo.
repeated = api.repeated(token)
assert repeated(0) is token and repeated(65535) is token
finished = []


class Finish:
  def __del__(self):
    finished.append(add(40, 2))


assert api.observed(lambda _: Finish())(token) is None
gc.collect()
assert finished == [42]
del api
gc.collect()
assert active() is None
assert caught_callback(11) == 11
assert repeated(32768) is token
