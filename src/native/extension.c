// A thread may execute distinct modules concurrently. Each module owns
// its imports, while the GC and the error boundary are thread-local.
#include <setjmp.h>

typedef struct {
  PyObject *bindings;
} ModuleState;

typedef struct CallScope {
  struct CallScope *outer;
  PyObject *bindings;
  jmp_buf failure;
  PyObject **temporary;
  size_t length, capacity;
} CallScope;

extern void gc_suspend(void);
extern void gc_resume(void);
static _Thread_local CallScope top;
static _Thread_local CallScope *scope;

_Noreturn static void py_error(void) {
  if (!PyErr_Occurred()) PyErr_SetString(PyExc_RuntimeError, "Goo extension call failed");
  // Only generated C code jumps to this boundary. Rust and Python calls
  // have returned before we inspect their status or raise a Goo trap.
  longjmp(scope->failure, 1);
}

// Keep track of new references while constructing arguments and results.
// A Python exception may interrupt any nested conversion. References
// transferred to a container, the Goo GC or the caller leave this set.
static PyObject *checked(PyObject *value) {
  if (!value) py_error();
  if (scope->length == scope->capacity) {
    size_t capacity = scope->capacity ? scope->capacity * 2 : 16;
    PyObject **items = PyMem_Realloc(scope->temporary, capacity * sizeof(PyObject *));
    if (!items) {
      Py_DECREF(value);
      PyErr_NoMemory();
      py_error();
    }
    scope->temporary = items;
    scope->capacity = capacity;
  }
  scope->temporary[scope->length++] = value;
  return value;
}

static PyObject *transfer(PyObject *value) {
  for (size_t i = scope->length; i; i--) {
    if (scope->temporary[i - 1] == value) {
      scope->temporary[i - 1] = scope->temporary[--scope->length];
      return value;
    }
  }
  trap("invalid extension reference transfer");
}

static void leave_scope(void) {
  goo_reset();
  py_release();
  while (scope->length) Py_DECREF(scope->temporary[--scope->length]);
  PyMem_Free(scope->temporary);
  scope->temporary = NULL;
  scope->capacity = 0;
  CallScope *outer = scope->outer;
  if (outer) {
    PyMem_Free(scope);
    gc_resume();
  }
  scope = outer;
  imports = outer ? outer->bindings : NULL;
  Py_LeaveRecursiveCall();
}

static PyObject *guard(PyObject *module, PyObject *args, PyCFunction body) {
  ModuleState *state = PyModule_GetState(module);
  if (!state || !state->bindings) {
    PyErr_SetString(PyExc_RuntimeError, "Goo module has been cleared");
    return NULL;
  }
  if (Py_EnterRecursiveCall(" while calling a Goo extension")) return NULL;
  CallScope *call = &top;
  if (scope) {
    call = PyMem_Calloc(1, sizeof(CallScope));
    if (!call) {
      Py_LeaveRecursiveCall();
      return PyErr_NoMemory();
    }
    gc_suspend();
  }
  call->outer = scope;
  scope = call;
  scope->bindings = state->bindings;
  imports = state->bindings;
  if (setjmp(scope->failure)) {
    PyObject *error = PyErr_GetRaisedException();
    leave_scope();
    PyErr_SetRaisedException(error);
    return NULL;
  }
  PyObject *result = transfer(body(module, args));
  leave_scope();
  return result;
}

static void expect_type(int ok, const char *type, PyObject *arg) {
  if (!ok) {
    PyErr_Format(PyExc_TypeError, "expected %s, received %.200s", type, Py_TYPE(arg)->tp_name);
    py_error();
  }
}

static void arity(PyObject *args, Py_ssize_t count) {
  if (PyTuple_GET_SIZE(args) != count) {
    PyErr_Format(PyExc_TypeError, "expected %zd arguments, received %zd", count, PyTuple_GET_SIZE(args));
    py_error();
  }
}

static int module_traverse(PyObject *module, visitproc visit, void *arg) {
  ModuleState *state = PyModule_GetState(module);
  Py_VISIT(state->bindings);
  return 0;
}

static int module_clear(PyObject *module) {
  ModuleState *state = PyModule_GetState(module);
  Py_CLEAR(state->bindings);
  return 0;
}

static void module_free(void *module) {
  module_clear((PyObject *)module);
}

static PyObject *initialize(PyObject *, PyObject *);

static int module_exec(PyObject *module) {
  ModuleState *state = PyModule_GetState(module);
  state->bindings = PyDict_New();
  if (!state->bindings) return -1;
  PyObject *result = guard(module, NULL, initialize);
  if (!result) return -1;
  Py_DECREF(result);
  return 0;
}
