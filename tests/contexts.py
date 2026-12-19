"""Exercise the same Python contexts in a Goo bytecode module and extension."""

import contextlib
import gc
import importlib.util
import sys
import weakref


def check(path):
  spec = importlib.util.spec_from_file_location("contexts", path)
  api = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(api)
  events = []

  class Manager:
    def __init__(self, value, suppress=False):
      self.value = value
      self.suppress = suppress

    def __enter__(self):
      events.append(("enter", self.value))
      return self.value

    def __exit__(self, kind, error, trace):
      if error is None:
        assert kind is trace is None
      else:
        assert kind is type(error)
        assert sys.exception() is error
        assert error.__traceback__ is trace
      events.append(("exit", self.value, kind))
      return self.suppress

  a, b = Manager(1), Manager(2)
  a.__enter__ = lambda: False
  b.__exit__ = lambda *args: False
  assert api.nested(a, b, lambda x, y: (x, y)) == (1, 2)
  assert events == [
    ("enter", 1), ("enter", 2), ("exit", 2, None), ("exit", 1, None),
  ]
  events.clear()
  assert api.control(Manager) == 202
  assert events == [event for i in range(4) for event in [
    ("enter", i), ("enter", i + 10), ("exit", i + 10, None), ("exit", i, None),
  ]]

  value = object()
  assert api.kept(Manager(value)) is value
  assert api.from_loop(Manager(value)) is value
  events.clear()

  # Resolve both methods before entry. Even replacing the class hook in
  # __enter__ leaves the previously bound exit method in place.
  class Changed(Manager):
    def __enter__(self):
      Changed.__exit__ = lambda *args: events.append("late")
      return super().__enter__()

  assert api.from_loop(Changed(7)) == 7
  assert events == [("enter", 7), ("exit", 7, None)]
  events.clear()

  class Static:
    @staticmethod
    def __enter__():
      return 8

    @classmethod
    def __exit__(cls, *info):
      assert cls is Static and info == (None, None, None)
      events.append("static")

  assert api.from_loop(Static()) == 8
  assert events == ["static"]
  events.clear()

  def fail(*args):
    raise LookupError("missing")

  b.suppress = True
  assert api.nested(a, b, fail) == 1
  assert events[-2:] == [("exit", 2, LookupError), ("exit", 1, None)]
  b.suppress = False
  a.suppress = True
  assert api.nested(a, b, fail) is a
  assert events[-2:] == [("exit", 2, LookupError), ("exit", 1, LookupError)]

  class BrokenEnter(Manager):
    def __enter__(self):
      raise KeyError("enter")

  events.clear()
  assert api.nested(a, BrokenEnter(2), fail) is a
  assert events == [("enter", 1), ("exit", 1, KeyError)]
  assert api.nested(a, object(), fail) is a
  assert events[-1] == ("exit", 1, TypeError)

  class BrokenExit(Manager):
    def __exit__(self, *args):
      raise ArithmeticError("exit")

  class BrokenTruth:
    def __bool__(self):
      raise ArithmeticError("truth")

  assert api.nested(a, BrokenExit(2), lambda x, y: 42) is a
  assert events[-1] == ("exit", 1, ArithmeticError)
  a.suppress = False
  for manager in (BrokenExit(2), Manager(2, BrokenTruth())):
    try:
      api.nested(a, manager, fail)
    except ArithmeticError as error:
      assert isinstance(error.__context__, LookupError)
    else:
      raise AssertionError("exit failure was swallowed")
    assert events[-1] == ("exit", 1, ArithmeticError)

  # An inner invocation of the same extension must return through its
  # own Python frame before the outer manager sees the exception.
  observed = []

  def reenter():
    try:
      api.nested(a, b, fail)
    finally:
      observed.append(True)

  try:
    raise ValueError("prior")
  except ValueError as prior:
    assert api.handle(contextlib.suppress(LookupError), reenter, 3) == 3
    assert sys.exception() is prior
  assert len(observed) == 3
  assert sys.exception() is None
  assert api.checked(contextlib.suppress(AssertionError, RuntimeError)) == 42
  assert api.handle(contextlib.nullcontext(), lambda: 2, 2) == 78

  class Token:
    pass

  refs = weakref.WeakSet()

  def fleeting():
    token = Token()
    refs.add(token)
    raise LookupError(token)

  assert api.handle(contextlib.suppress(LookupError), fleeting, 512) == 512
  gc.collect()
  assert not refs, len(refs)

  # The manager's class, descriptors and exception must retain no
  # additional references after either a normal or a suppressed exit.
  manager = contextlib.nullcontext(value)
  namespace, = gc.get_referents(type(manager).__dict__)
  watched = (value, manager, type(manager).__enter__, type(manager).__exit__, namespace)
  before = tuple(map(sys.getrefcount, watched))
  for _ in range(100):
    assert api.from_loop(manager) is value
  gc.collect()
  assert tuple(map(sys.getrefcount, watched)) == before
  print(path, "context protocol, nested transfers and error cleanup passed")


for path in sys.argv[1:]:
  check(path)
