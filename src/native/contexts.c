// Leave only generated C frames. A Python call has already returned
// an error, and a Rust allocator call never crosses this boundary.
#include <setjmp.h>

extern size_t gc_depth(void);
extern void gc_unwind(size_t);

typedef struct GooContext {
  struct GooContext *outer;
  PyObject *exit;
  PyObject *error, *previous;
  size_t depth;
  Temporaries temporaries;
  jmp_buf failure;
} GooContext;

_Noreturn static void py_raise_context(void) {
  if (!PyErr_Occurred()) PyErr_SetString(PyExc_RuntimeError, "Goo context failed");
  longjmp(active_context->failure, 1);
}

// Resolve a protocol method on the type, bypassing instance attributes.
// Bind descriptors just as special method lookup does for ordinary Python.
static PyObject *py_special(PyObject *owner, const char *name) {
  PyTypeObject *type = Py_TYPE(owner);
  PyObject *mro = type->tp_mro;
  for (Py_ssize_t i = 0; i < PyTuple_GET_SIZE(mro); i++) {
    PyObject *dict = PyType_GetDict((PyTypeObject *)PyTuple_GET_ITEM(mro, i));
    if (!dict) return NULL;
    PyObject *method = Py_XNewRef(PyDict_GetItemString(dict, name));
    Py_DECREF(dict);
    if (!method) continue;
    descrgetfunc get = Py_TYPE(method)->tp_descr_get;
    if (!get) return method;
    PyObject *bound = get(method, owner, (PyObject *)type);
    Py_DECREF(method);
    return bound;
  }
  PyErr_Format(PyExc_TypeError, "'%.200s' object does not support the context manager protocol (missing %s)",
    type->tp_name, name);
  return NULL;
}

static GooContext *py_push_context(GooContext *ctx) {
  ctx->outer = active_context;
  ctx->depth = gc_depth();
  push_temporaries(&ctx->temporaries);
  active_context = ctx;
  return ctx;
}

static GooContext *py_enter_cleanup(void) {
  GooContext *ctx = PyMem_Calloc(1, sizeof(GooContext));
  if (!ctx) {
    PyErr_NoMemory();
    py_error();
  }
  return py_push_context(ctx);
}

static GooContext *py_enter_context(W ref, W *binding) {
  PyObject *manager = py_get(ref);
#if PY_MINOR_VERSION >= 14
  PyObject *exit = py_special(manager, "__exit__");
  PyObject *enter = exit ? py_special(manager, "__enter__") : NULL;
#else
  PyObject *enter = py_special(manager, "__enter__");
  PyObject *exit = enter ? py_special(manager, "__exit__") : NULL;
#endif
  if (!enter || !exit) {
    Py_XDECREF(enter);
    Py_XDECREF(exit);
    py_error();
  }
  // The temporary reference list changes between setjmp and longjmp,
  // so keep it off the C stack.
  GooContext *ctx = PyMem_Calloc(1, sizeof(GooContext));
  if (!ctx) {
    Py_DECREF(enter);
    Py_DECREF(exit);
    PyErr_NoMemory();
    py_error();
  }
  PyObject *value = PyObject_CallNoArgs(enter);
  Py_DECREF(enter);
  if (!value) {
    Py_DECREF(exit);
    PyMem_Free(ctx);
    py_error();
  }
  if (binding) {
    *binding = gc_foreign((uintptr_t)value);
    py_release();
  } else {
    Py_DECREF(value);
  }
  ctx->exit = exit;
  return py_push_context(ctx);
}

static PyObject *py_pop_context(void) {
  GooContext *ctx = active_context;
  active_context = ctx->outer;
  PyObject *exit = ctx->exit;
  free_temporaries();
  PyMem_Free(ctx);
  return exit;
}

// Fetch the raised object before discarding temporaries. Preserve the
// caller's handled exception and rethrow interrupts to the next boundary.
static W py_caught_error(void) {
  PyObject *error = PyErr_GetRaisedException();
  gc_unwind(active_context->depth);
  py_pop_context();
  if (!PyErr_GivenExceptionMatches(error, PyExc_Exception)) {
    PyErr_SetRaisedException(error);
    py_error();
  }
  return py_hold(error);
}

// Keep the original Python exception active during a Goo exit. A failure
// in that exit jumps back to the same boundary once, with the new error.
_Noreturn static void py_rethrow_cleanup(void) {
  PyObject *error = active_context->error;
  PyObject *previous = active_context->previous;
  py_pop_context();
  PyErr_SetHandledException(previous);
  Py_XDECREF(previous);
  PyErr_SetRaisedException(error);
  py_error();
}

static void py_cleanup_error(void) {
  GooContext *ctx = active_context;
  PyObject *error = PyErr_GetRaisedException();
  gc_unwind(ctx->depth);
  if (ctx->error) {
    Py_SETREF(ctx->error, error);
    py_rethrow_cleanup();
  }
  ctx->error = error;
  ctx->previous = PyErr_GetHandledException();
  PyErr_SetHandledException(error);
}

static void py_leave_context(void) {
  PyObject *exit = py_pop_context();
  PyObject *result = PyObject_CallFunctionObjArgs(exit, Py_None, Py_None, Py_None, NULL);
  Py_DECREF(exit);
  if (!result) py_error();
  Py_DECREF(result);
}

static void py_context_error(void) {
  PyObject *error = PyErr_GetRaisedException();
  gc_unwind(active_context->depth);
  PyObject *exit = py_pop_context();
  PyObject *previous = PyErr_GetHandledException();
  PyErr_SetHandledException(error);
  PyObject *trace = PyException_GetTraceback(error);
  PyObject *result = PyObject_CallFunctionObjArgs(exit, (PyObject *)Py_TYPE(error),
    error, trace ? trace : Py_None, NULL);
  Py_XDECREF(trace);
  Py_DECREF(exit);
  int suppress = result ? PyObject_IsTrue(result) : -1;
  Py_XDECREF(result);
  PyErr_SetHandledException(previous);
  Py_XDECREF(previous);
  if (suppress == 0) PyErr_SetRaisedException(error);
  else Py_DECREF(error);
  if (suppress <= 0) py_error();
}
