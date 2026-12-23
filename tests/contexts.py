"""Exercise the same Python contexts in a Goo bytecode module and extension."""

import contextlib
import gc
import importlib.util
import sys
import weakref


def check_mixed(api):
  # Compare the Goo protocol inside real Python managers with the
  # equivalent Python statement, including the handled exception.
  def reference(outer, inner, record):
    class Stage:
      def __init__(self, number):
        self.number = number

      def __enter__(self):
        return record("enter", self.number)

      def __exit__(self, *args):
        record("exit", self.number)

    with outer:
      with Stage(1) as a:
        with inner:
          with Stage(record("next", a) + 1) as b:
            return record("body", a + b)
        return record("resumed", a)
    return -1

  def run(action, failures, suppress):
    events = []

    def chain(error):
      result = []
      while error is not None:
        result.append(error.args)
        error = error.__context__
      return result

    def record(event, number):
      events.append((event, number, chain(sys.exception())))
      if (event, number) in failures:
        raise LookupError(event, number)
      return number

    class Manager:
      def __init__(self, name):
        self.name = name

      def __enter__(self):
        record("enter", self.name)

      def __exit__(self, kind, error, trace):
        if error is not None:
          assert error is sys.exception()
          assert error.__traceback__ is trace
        record("exit", self.name)
        return self.name == suppress

    try:
      result = action(Manager("outer"), Manager("inner"), record)
    except LookupError as exc:
      result = chain(exc)
    return events, result

  for failures in [
    (), (("enter", "outer"),), (("enter", 1),), (("enter", "inner"),),
    (("next", 1),), (("next", 1), ("exit", "inner")), (("enter", 2),), (("body", 3),),
    (("exit", 2),), (("exit", 1),), (("exit", "inner"),),
    (("body", 3), ("exit", 2)), (("body", 3), ("exit", 1)),
    (("body", 3), ("exit", 2), ("exit", "inner"), ("exit", 1)),
  ]:
    for suppress in (None, "outer", "inner"):
      prior = sys.exception()
      expected = run(reference, failures, suppress)
      actual = run(api.mixed, failures, suppress)
      assert actual == expected, (failures, suppress, actual, expected)
      assert sys.exception() is prior


def check_outcomes(api):
  events = []
  prior = sys.exception()
  manager = contextlib.nullcontext()
  failure = LookupError("missing")

  def fail():
    raise failure

  assert api.handle_python(manager, lambda: 7, events.append, False) == 7
  assert events == ["enter", "success"]
  events.clear()
  assert api.handle_python(manager, fail, events.append, True) == -1
  assert events == ["enter", failure]
  events.clear()
  failure.__traceback__ = None
  try:
    api.handle_python(manager, fail, events.append, False)
  except LookupError as exc:
    assert exc is failure
    trace = exc.__traceback__
    while trace.tb_next:
      trace = trace.tb_next
    assert trace.tb_frame.f_code is fail.__code__
    del trace
  else:
    raise AssertionError("exit lost the original failure")
  assert events == ["enter", failure]
  assert sys.exception() is prior
  events.clear()

  class BrokenExit(contextlib.nullcontext):
    def __exit__(self, *args):
      raise failure

  assert api.handle_exit(BrokenExit(), events.append) == -2
  assert events == ["enter", failure]
  events.clear()

  def record(event, n):
    events.append(event)
    if event == "exit":
      raise KeyError(n)
    return n

  # An inner cleanup raises while leaving with a return or an Err.
  # Once Python suppresses that exception neither transfer is pending.
  for failed in (True, False):
    suppress = contextlib.suppress(KeyError)
    assert api.interrupted_transfer(suppress, events.append, record, failure, failed) == -3
    assert events == ["enter", "enter", "exit", "resumed", "success"]
    events.clear()

  assert api.mixed_status(2, lambda: 3, events.append) == 5
  assert api.mixed_status(2, fail, events.append) == 0
  try:
    api.mixed_status(None, fail, events.append)
  except ValueError as exc:
    assert str(exc) == "value is None"
  else:
    raise AssertionError("exit failed to translate the missing value")
  assert events == [failure]
  events.clear()

  try:
    api.preserve_python(fail, events.append)
  except LookupError as exc:
    assert exc is failure
  else:
    raise AssertionError("a str hook intercepted a Python exception")
  # A str status cannot represent this exception. Reporting success
  # could cause a transaction to commit while its body unwinds.
  assert events == []
  assert api.preserve_python(lambda: 7, events.append) == 7
  assert events == ["cleanup"]
  events.clear()

  def explode_on_exit(event):
    events.append(event)
    if event == "success":
      raise RuntimeError("exit")

  try:
    api.handle_python(manager, lambda: 7, explode_on_exit, True)
  except RuntimeError as exc:
    assert str(exc) == "exit"
  else:
    raise AssertionError("the manager handled its own exit")
  assert events == ["enter", "success"]
  events.clear()

  def interrupt():
    raise KeyboardInterrupt()

  try:
    api.handle_python(manager, interrupt, events.append, True)
  except KeyboardInterrupt:
    pass
  else:
    raise AssertionError("a Python interrupt was suppressed")
  assert events == ["enter"]
  events.clear()

  for raised, expected in [(False, "checked"), (True, "raised")]:
    assert api.separate(fail, events.append, raised) == -1
    assert events == [(expected, failure)]
    events.clear()
  assert api.separate(lambda: 7, events.append, True) == 7
  assert events == ["success"]
  events.clear()
  try:
    api.separate(interrupt, events.append, True)
  except KeyboardInterrupt:
    pass
  else:
    raise AssertionError("Outcome suppressed an interrupt")
  assert events == []
  assert sys.exception() is prior


def check(path):
  spec = importlib.util.spec_from_file_location("contexts", path)
  api = importlib.util.module_from_spec(spec)
  spec.loader.exec_module(api)
  check_mixed(api)
  check_outcomes(api)
  try:
    raise ValueError("prior")
  except ValueError:
    check_mixed(api)
    check_outcomes(api)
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

  # A captured failure leaves the manager by ordinary return. The outer
  # Python export raises it after cleanup, with the original traceback.
  failure = LookupError("captured")

  def raise_saved():
    raise failure

  assert api.checked_exit(b, lambda: 6, events.append) == 7
  assert events == [("enter", 2), False, ("exit", 2, None)]
  events.clear()
  b.suppress = True
  try:
    api.checked_exit(b, raise_saved, events.append)
  except LookupError as error:
    assert error is failure
    trace = error.__traceback__
    while trace.tb_next:
      trace = trace.tb_next
    assert trace.tb_frame.f_code is raise_saved.__code__
    del trace
  else:
    raise AssertionError("manager suppressed a returned Result")
  failure.__traceback__ = None
  assert events == [("enter", 2), True, ("exit", 2, None)]
  events.clear()
  assert api.unchecked_exit(b, fail) == -1
  assert events == [("enter", 2), ("exit", 2, LookupError)]
  events.clear()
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

  # Re-enter the module while a Goo exit is handling the body error,
  # then replace that error. Both exceptions must release their tokens.
  def record(event, number):
    if event == "body":
      fleeting()
    if event == "exit" and number == 2:
      prior = sys.exception()
      assert isinstance(prior, LookupError)
      assert api.from_loop(contextlib.nullcontext(3)) == 3
      assert sys.exception() is prior
      fleeting()
    return number

  for _ in range(128):
    assert api.mixed(contextlib.suppress(LookupError), contextlib.nullcontext(), record) == -1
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
