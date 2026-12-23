use super::*;

#[test]
fn python_hosts_keep_exception_identity_tracebacks_and_active_handlers() {
  for host in python_types::hosts() {
    python_client(
      host,
      "capture",
      r#"
      use python::{PyObject, operator, sys};
      pub fn capture(call: PyObject) -> Exception? {
        operator::call(call).#try().err()
      }
      pub fn selective(call: PyObject) -> (str, str)? {
        match #try(operator::call(call), LookupError) {
          Result::Ok(_) => None,
          Result::Err(e) => (e.name, e.message),
        }
      }
      pub fn invoke(call: PyObject) -> Result<PyObject, Exception> {
        #try(operator::call(call))!
      }
      pub fn inspect(call: PyObject) -> (PyObject, PyObject) {
        match #try(operator::call(call), ValueError | TypeError) {
          Result::Ok(x) => (x, sys::exception()),
          Result::Err(e: ValueError) => (e, sys::exception()),
          Result::Err(e: TypeError) => (e, sys::exception()),
        }
      }
      pub fn echo(error: LookupError) -> Exception { error }
      pub fn choice(error: ValueError | KeyError) -> ValueError | KeyError { error }
      pub fn pass_to_python(call: PyObject, error: Exception) -> PyObject {
        operator::call(call, error)
      }
      pub fn capture_argument(call: PyObject) -> bool {
        #try(operator::call(call, int("x")), ValueError).is_err()
      }
      "#,
      r#"
import sys
sys.path.insert(0, ".")
import capture as api

class Missing(LookupError):
  pass

class Signal(BaseException):
  @property
  def __class__(self):
    return ValueError

def trigger():
  raise failure

def check_original(call):
  try:
    call(trigger)
  except BaseException as escaped:
    assert escaped is failure
    traceback = escaped.__traceback__
    while traceback.tb_next:
      traceback = traceback.tb_next
    assert traceback.tb_frame.f_code is trigger.__code__
  else:
    raise AssertionError(f"swallowed {failure!r}")

token = object()
assert api.capture(lambda: token) is None
assert api.invoke(lambda: token) is token
assert api.selective(lambda: token) is None
assert api.capture_argument(lambda _: sys.exit("argument ran too late"))
try:
  raise OSError("outside")
except OSError as active:
  failure = Missing("field")
  failure.__cause__ = RuntimeError("cause")
  assert api.capture(trigger) is failure
  assert api.selective(trigger) == ("Missing", "field")
  assert api.echo(failure) is failure
  assert api.pass_to_python(lambda e: e, failure) is failure
  check_original(api.invoke)
  assert failure.__context__ is active and str(failure.__cause__) == "cause"
  for failure in [KeyError("key"), ValueError("value")]:
    assert api.choice(failure) is failure
  for failure in [ValueError("value"), TypeError("type")]:
    error, caller = api.inspect(trigger)
    assert error is failure and caller is active
    check_original(api.selective)
  for failure in [KeyboardInterrupt(), SystemExit(7), Signal(), GeneratorExit()]:
    check_original(api.capture)
    check_original(api.invoke)
  for invalid in [object(), TypeError(), KeyError, Signal()]:
    for fn in [api.echo, api.choice]:
      try:
        fn(invalid)
      except TypeError:
        pass
      else:
        raise AssertionError("invalid exception argument")
  assert sys.exception() is active
assert sys.exception() is None
      "#,
    );
  }
}

#[test]
fn portable_operations_have_python_exception_types_at_the_module_boundary() {
  for host in python_types::hosts() {
    python_client(
      host,
      "portable",
      r#"
      pub fn divide(n: i32) -> i32 { 12 / n }
      pub fn read(name: str) -> i32 {
        let items: dict<str, i32> = {"key": 1};
        items[name]
      }
      pub fn parse(text: str) -> int { int(text) }
      pub fn error(text: str) -> ValueError? { int(text).#try(ValueError).err() }
      pub fn echo(error: OSError) -> OSError { error }
      "#,
      r#"
import sys
sys.path.insert(0, ".")
import portable as api
for fn, arg, kind in [
  (api.divide, 0, ZeroDivisionError),
  (api.read, "missing", KeyError),
  (api.parse, "bad", ValueError),
]:
  try:
    fn(arg)
  except kind:
    pass
  else:
    raise AssertionError(kind)
assert api.error("1") is None
assert type(api.error("bad")) is ValueError
error = FileNotFoundError("file")
assert api.echo(error) is error
      "#,
    );
  }
}
