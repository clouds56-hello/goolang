"""A forwarded Python call should see the arguments exactly once, in order."""

from contextlib import suppress
import gc
from pathlib import Path
import sys
import weakref

sys.path.insert(0, str(Path.cwd()))
import expanded as api


def record(*args, **kwargs):
  return args, list(kwargs.items())


def failure(kind, function, *args):
  try:
    function(*args)
  except kind as error:
    return error
  raise AssertionError(f"{function} did not raise {kind}")


def unexpected(*args, **kwargs):
  raise AssertionError("reached the callee after a failed argument")


class Item:
  def __bool__(self):
    raise AssertionError("unexpected truth test")

  def __eq__(self, _):
    raise AssertionError("unexpected comparison")


class Stream:
  def __init__(self, items):
    self.items = iter(items)
    self.iterations = 0

  def __iter__(self):
    self.iterations += 1
    assert self.iterations == 1
    events.append("iter")
    return self

  def __next__(self):
    events.append("next")
    return next(self.items)


class Mapping:
  def __init__(self, entries):
    self.entries = entries

  def keys(self):
    events.append("keys")
    return iter(self.entries)

  def __getitem__(self, key):
    events.append(("get", key))
    gc.collect()
    assert api.forward(record, (), {}) == ((), [])
    return self.entries[key]


class Dictionary(dict):
  def keys(self):
    return ["changed"]

  def __getitem__(self, key):
    return 2


class CustomIteration(Dictionary):
  def __iter__(self):
    return iter(self.keys())


for mapping in [Dictionary(a=1), CustomIteration(a=1)]:
  assert api.keywords(record, mapping) == record(**mapping)


class Colliding(str):
  def __hash__(self):
    return 3

  def __eq__(self, other):
    events.append((str(self), str(other)))
    return str(self) == str(other)


events = []
sparse = {"unused": 0, Colliding("first"): 1, Colliding("second"): 2}
del sparse["unused"]
events.clear()
expected = record(**sparse)
comparisons = events.copy()
events.clear()
assert api.keywords(record, sparse) == expected
assert events == comparisons
events.clear()
item = Item()
settings = {"z": item, "a": None, "class": False, "x.y": 3, "": 8, "名": 9}
assert api.forward(record, Stream((1, None, item)), Mapping(settings)) == (
  (1, None, item), list(settings.items()))
assert events == ["iter", "next", "next", "next", "next", "keys", *(("get", k) for k in settings)], events
assert api.forward(record, {"a": 1, "b": 2}, {}) == (("a", "b"), [])
assert api.keywords(record, settings) == ((), list(settings.items()))
assert api.typed_keywords(record, settings) == ((), list(settings.items()))
assert api.union_keywords(record, {"a": 2, "b": "go"}) == ((), [("a", 2), ("b", "go")])
assert api.keyword_receiver(record, settings) == ((17,), list(settings.items()))
assert api.skip_keywords(unexpected) == 4
assert api.handle_keywords(suppress(TypeError), unexpected, {1: item}) == 2
assert api.handle_keywords(suppress(TypeError), record, settings) == 1
assert api.positional(record, [item, None]) == ((item, None), [])
assert api.forward(record, (), {}) == ((), [])
assert api.construct([{"a": 0, "b": 1}], {"a": 2}) == {"a": 2, "b": 1}
assert api.precedence({}) == {"size": 32}
assert api.stored(record, unexpected) == ((1, 2), [("n", 3)])
assert api.via_dot(record, [1, 2], settings) == ((17, 1, 2), list(settings.items()))
assert api.through_macro(record, [item], settings) == ((item,), list(settings.items()))
assert api.using_default(record, [item], settings) == ((item,), list(settings.items()))
assert api.using_default(unexpected, None, None, item) is item
assert api.mixed(record, [1], (4, 5), {"w": 8}, {"q": 10}) == (
  tuple(range(7)), [("x", 7), ("w", 8), ("y", 9), ("q", 10)])
args, labels = api.static_inputs(record)
assert args == (1, 2, 3, 4, "a", "b", 99, 100, 5, 6)
assert labels == [("z", 8), ("a", 9)]
callback = api.via_callback(record, settings)
gc.collect()
assert callback(iter([item])) == ((item,), list(settings.items()))
assert api.leave(unexpected, [item]) == 3


def get_call():
  events.append("call")
  return record


def make():
  events.append("make")
  return Mapping({"x": item})


events.clear()
assert api.make_keywords(get_call, make) == ((), [("x", item)])
assert events == ["call", "make", "keys", ("get", "x")]


class Temporary(dict):
  def __call__(self, **kwargs):
    return kwargs


def make_temporary(**extra):
  source = Temporary(x=item, **extra)
  weakref.finalize(source, lambda: events.append(api.keywords(record, {})))
  return source


def observe(**kwargs):
  events.append(kwargs["x"])


events.clear()
api.make_keywords(lambda: observe, make_temporary)
assert events == [((), []), item]
events.clear()
api.filtered_keywords(observe, lambda: make_temporary(labels=item))
assert events == [((), []), item]
events.clear()
retained = api.reuse_keywords(observe, make_temporary)
assert events == [item] and retained["x"] is item
del retained
assert api.callable_mapping(lambda: Temporary(x=item)) == {"x": item}


def reenter(**kwargs):
  original.clear()
  gc.collect()
  assert api.keywords(record, kwargs) == ((), list(settings.items()))
  return kwargs


original = settings.copy()
assert api.keywords(reenter, original) == settings and not original

# This CPython test callable exposes the actual dict passed to tp_call.
try:
  from _testcapi import meth_varargs_keywords
except ImportError:
  pass
else:
  for fn in (api.keywords, api.typed_keywords):
    _, args, captured = fn(meth_varargs_keywords, settings)
    assert args == () and captured is not settings
    assert list(captured.items()) == list(settings.items())
    captured.clear()
    assert settings["z"] is item


class Ephemeral:
  def keys(self):
    return ["x"]

  def __getitem__(self, key):
    value = Item()
    ephemeral.append(weakref.ref(value))
    return value


ephemeral = []
assert api.after_keywords(lambda **kw: None, Ephemeral(), lambda: ephemeral[0]()) is None
assert len(ephemeral) == 1


class Repeated(Ephemeral):
  def keys(self):
    return ["x", "x"]


for _ in range(16):
  failure(TypeError, api.keywords, unexpected, Repeated())
gc.collect()
assert len(ephemeral) == 17 and all(ref() is None for ref in ephemeral)

data = [1, 2]


def mutate():
  data.append(3)
  return None


assert api.aliases(record, data, mutate) == ((1, 2, None, 1, 2, 3), [("p", 3)])


class Receiver:
  @property
  def invoke(self):
    events.append("lookup")
    return record


def receiver():
  events.append("receiver")
  return Receiver()


def take(key):
  events.append(key)
  if key == "args":
    return Stream([3])
  if key in ("extra", "last"):
    return Mapping({key: item})
  return key


events.clear()
assert api.member(receiver, take) == (("a", 3, "b"), [
  ("c", "c"), ("extra", item), ("d", "d"), ("last", item)])
assert events == ["receiver", "lookup", "a", "args", "iter", "next", "next", "b", "c",
  "extra", "keys", ("get", "extra"), "d", "last", "keys", ("get", "last")]

for value in (1, None, item):
  failure(TypeError, api.positional, unexpected, value)
for value in (1, None, item, [("ok", item)], {42: item}):
  failure(TypeError, api.keywords, unexpected, value)
for options in ({"x": 0}, {"y": 0}):
  failure(TypeError, api.mixed, unexpected, [], [], options, {})
events.clear()
failure(TypeError, api.take, unexpected, {"a": 0}, Mapping({"a": 0, "later": 1}))
assert events == ["keys"]
assert api.context(suppress(TypeError), unexpected, 0, {}) == 2
assert api.context(suppress(TypeError), unexpected, [], {None: 1}) == 2
assert api.context(suppress(TypeError), record, [], settings) == 1


def stopped(key):
  if key == "extra":
    return {"c": 1}
  if key in ("d", "last"):
    raise AssertionError("evaluated after collision")
  return []


failure(TypeError, api.member, receiver, stopped)
error = LookupError("source error")


def broken():
  yield item
  raise error


class BadKeys:
  def keys(self):
    raise error


class BadItem(Mapping):
  def __getitem__(self, key):
    raise error


assert failure(LookupError, api.positional, unexpected, broken()) is error
assert failure(LookupError, api.keywords, unexpected, BadKeys()) is error
assert failure(LookupError, api.keywords, unexpected, BadItem({"x": 1})) is error


def expansion_error(error, source):
  class Failing:
    def keys(self):
      if source == "keys":
        raise error
      return ["key"]

    def __getitem__(self, key):
      raise error

  mapping = Failing()
  expected = failure(Exception, lambda: unexpected(**mapping))
  actual = failure(type(expected), api.keywords, unexpected, mapping)
  assert (actual is error) == (expected is error)


for source in ["keys", "getitem"]:
  for problem in [KeyError(), KeyError("a"), KeyError(0), KeyError("a", "b"),
    AttributeError("absent"), LookupError("unavailable"), TypeError("bad")]:
    expansion_error(problem, source)


def cleanup(refs):
  def stream():
    value = Item()
    refs.append(weakref.ref(value))
    yield value

  value = Item()
  refs.append(weakref.ref(value))
  failure(TypeError, api.mixed, unexpected, stream(), (), {"a": value}, {"a": None})


refs = []
for _ in range(80):
  cleanup(refs)
gc.collect()
assert all(ref() is None for ref in refs)
