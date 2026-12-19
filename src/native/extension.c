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
  Temporaries temporaries;
#ifdef GOO_CONTEXTS
  struct GooContext *saved_context;
#endif
} CallScope;

extern void gc_suspend(void);
extern void gc_resume(void);
static _Thread_local CallScope top;
static _Thread_local CallScope *scope;

_Noreturn static void py_error(void) {
  if (!PyErr_Occurred()) PyErr_SetString(PyExc_RuntimeError, "Goo extension call failed");
  // Only generated C code jumps to this boundary. Rust and Python calls
  // have returned before we inspect their status or raise a Goo trap.
#ifdef GOO_CONTEXTS
  if (active_context) py_raise_context();
#endif
  longjmp(scope->failure, 1);
}

static void leave_scope(void) {
  goo_reset();
  py_release();
  free_temporaries();
#ifdef GOO_CONTEXTS
  active_context = scope->saved_context;
#endif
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
#ifdef GOO_CONTEXTS
  call->saved_context = active_context;
  active_context = NULL;
#endif
  call->outer = scope;
  push_temporaries(&call->temporaries);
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
