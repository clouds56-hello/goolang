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

// The array is sorted by UTF-8 name. Its indices still refer to the
// declaration order expected by the ordinary positional wrapper.
typedef struct {
  const char *name;
  Py_ssize_t slot;
} Keyword;

static int compare_keyword(const void *key, const void *entry) {
  return strcmp(key, ((const Keyword *)entry)->name);
}

static PyObject *keyword_call(PyObject *module, PyObject *args, PyObject *kwargs,
    PyCFunction body, const char *name, Py_ssize_t count, Py_ssize_t prefix,
    Py_ssize_t required, const Keyword *labels) {
  Py_ssize_t given = PyTuple_GET_SIZE(args);
  if (given < prefix || given > count) {
    return PyErr_Format(PyExc_TypeError, "%s() needs between %zd and %zd positional arguments",
      name, prefix, count);
  }
  PyObject *ordered = PyTuple_New(count);
  if (!ordered) return NULL;
  for (Py_ssize_t i = 0; i < given; i++) {
    PyTuple_SET_ITEM(ordered, i, Py_NewRef(PyTuple_GET_ITEM(args, i)));
  }

  PyObject *key, *value;
  Py_ssize_t pos = 0;
  while (kwargs && PyDict_Next(kwargs, &pos, &key, &value)) {
    if (!PyUnicode_Check(key)) {
      Py_DECREF(ordered);
      PyErr_SetString(PyExc_TypeError, "keywords must be strings");
      return NULL;
    }
    Py_ssize_t length;
    const char *text = PyUnicode_AsUTF8AndSize(key, &length);
    if (!text && !PyErr_ExceptionMatches(PyExc_UnicodeEncodeError)) {
      Py_DECREF(ordered);
      return NULL;
    }
    if (!text) PyErr_Clear();
    const Keyword *label = text && !memchr(text, 0, (size_t)length)
      ? bsearch(text, labels, (size_t)(count - prefix), sizeof(Keyword), compare_keyword)
      : NULL;
    if (!label || PyTuple_GET_ITEM(ordered, label->slot)) {
      // Formatting a str subclass can call back into Python. Release
      // the unfinished tuple before running any user code.
      Py_DECREF(ordered);
      const char *reason = label ? "multiple values for argument" : "an unexpected keyword argument";
      return PyErr_Format(PyExc_TypeError, "%s() got %s '%S'", name, reason, key);
    }
    PyTuple_SET_ITEM(ordered, label->slot, Py_NewRef(value));
  }
  for (Py_ssize_t i = 0; i < count - prefix; i++) {
    if (!PyTuple_GET_ITEM(ordered, labels[i].slot)) {
      if (labels[i].slot >= required) {
        PyTuple_SET_ITEM(ordered, labels[i].slot, Py_NewRef(Py_Ellipsis));
        continue;
      }
      Py_DECREF(ordered);
      return PyErr_Format(PyExc_TypeError, "%s() missing required argument '%s'", name, labels[i].name);
    }
  }
  PyObject *result = guard(module, ordered, body);
  Py_DECREF(ordered);
  return result;
}

static void expect_type(int ok, const char *type, PyObject *arg) {
  if (!ok) {
    PyErr_Format(PyExc_TypeError, "expected %s, received %.200s", type, Py_TYPE(arg)->tp_name);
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
