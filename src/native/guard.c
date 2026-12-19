// A Python entry can run in a native executable or in an extension.
// Isolate an interrupted heap before any arguments or captures are put
// in the new one. No jump crosses a Rust or Python call.
#include <setjmp.h>

typedef struct CallScope {
  struct CallScope *outer;
  PyObject *previous_imports;
  jmp_buf failure;
  Temporaries temporaries;
#ifdef GOO_CONTEXTS
  struct GooContext *saved_context;
#endif
} CallScope;

extern void gc_suspend(void);
extern void gc_resume(void);
static _Thread_local CallScope top;

_Noreturn static void py_escape(void) {
  if (!PyErr_Occurred()) PyErr_SetString(PyExc_RuntimeError, "Goo extension call failed");
  longjmp(scope->failure, 1);
}

static void leave_scope(void) {
  goo_reset();
  py_release();
  free_temporaries();
#ifdef GOO_CONTEXTS
  active_context = scope->saved_context;
#endif
  imports = scope->previous_imports;
  CallScope *outer = scope->outer;
  if (outer) PyMem_Free(scope);
#ifdef GOO_EXTENSION
  if (outer) gc_resume();
#else
  gc_resume();
#endif
  scope = outer;
  Py_LeaveRecursiveCall();
}

static PyObject *guard_call(PyObject *bindings, PyObject *target, PyObject *args, PyCFunction body) {
  if (Py_EnterRecursiveCall(" while calling Goo from Python")) return NULL;
  CallScope *call = &top;
  if (scope) {
    call = PyMem_Calloc(1, sizeof(CallScope));
    if (!call) {
      Py_LeaveRecursiveCall();
      return PyErr_NoMemory();
    }
    gc_suspend();
  }
#ifndef GOO_EXTENSION
  // A native program also has a live heap outside its first callback.
  else gc_suspend();
#endif
#ifdef GOO_CONTEXTS
  call->saved_context = active_context;
  active_context = NULL;
#endif
  call->outer = scope;
  call->previous_imports = imports;
  push_temporaries(&call->temporaries);
  scope = call;
  imports = bindings;
  if (setjmp(scope->failure)) {
    PyObject *error = PyErr_GetRaisedException();
    leave_scope();
    PyErr_SetRaisedException(error);
    return NULL;
  }
  PyObject *result = transfer(body(target, args));
  leave_scope();
  return result;
}

static void arity(PyObject *args, Py_ssize_t count) {
  if (PyTuple_GET_SIZE(args) != count) {
    PyErr_Format(PyExc_TypeError, "expected %zd arguments, received %zd", count, PyTuple_GET_SIZE(args));
    py_error();
  }
}
