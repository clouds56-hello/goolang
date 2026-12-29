#ifdef GOO_EXTENSION
// A thread may execute distinct modules concurrently. Each module owns
// its imports, while the GC and the error boundary are thread-local.

typedef struct {
  PyObject *bindings;
} ModuleState;

_Noreturn static void py_error(void) {
#ifdef GOO_CONTEXTS
  if (active_context) py_raise_context();
#endif
  py_escape();
}

static PyObject *guard(PyObject *module, PyObject *args, PyCFunction body) {
  ModuleState *state = PyModule_GetState(module);
  if (!state || !state->bindings) {
    PyErr_SetString(PyExc_RuntimeError, "Goo module has been cleared");
    return NULL;
  }
  return guard_call(state->bindings, module, args, body);
}

#else
// In an executable the descriptor holds the bindings directly, just
// like an embedded callback. A Python thread may reenter this code.
static PyObject *guard(PyObject *bindings, PyObject *args, PyCFunction body) {
  return guard_call(bindings, bindings, args, body);
}
#endif

static void expect_type(int ok, const char *type, PyObject *arg) {
  if (!ok) {
    PyErr_Format(PyExc_TypeError, "expected %s, received %.200s", type, Py_TYPE(arg)->tp_name);
    py_error();
  }
}

// Root the Python reference while allocating its Goo closure.
static W input_callable(W adapter, PyObject *arg) {
  W *slots = gc_enter(2);
  slots[0] = adapter;
  slots[1] = py_callable(arg);
  W closure = pack(slots, 2);
  gc_leave();
  return closure;
}

#ifdef GOO_EXTENSION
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

// The built-in still carries the module for guard(). The descriptor
// supplies the Python instance as the first ordinary argument.
static void bind_method(PyObject *module, const char *name) {
  PyObject *function = checked(PyObject_GetAttrString(module, name));
  PyObject *method = checked(PyInstanceMethod_New(function));
  if (PyModule_AddObjectRef(module, name, method) < 0) py_error();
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
#endif
