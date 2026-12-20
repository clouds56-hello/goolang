// The array is sorted by UTF-8 name. Its indices still refer to the
// declaration order expected by the ordinary positional wrapper.
typedef struct {
  const char *name;
  Py_ssize_t slot;
} Keyword;

static int compare_keyword(const void *key, const void *entry) {
  return strcmp(key, ((const Keyword *)entry)->name);
}

// Module exports and callbacks enter the same exception boundary with
// different owners of the Python bindings.
typedef PyObject *(*KeywordGuard)(PyObject *, PyObject *, PyCFunction);

static PyObject *keyword_call(KeywordGuard enter, PyObject *target,
    PyObject *args, PyObject *kwargs,
    PyCFunction body, const char *name, Py_ssize_t count, Py_ssize_t prefix,
    Py_ssize_t required, const Keyword *labels, PyObject *defaults) {
  // Exports use Ellipsis as a request to run a Goo initializer. For
  // callbacks, fill only genuinely missing slots from the captured tuple.
  if (defaults == Py_None) defaults = NULL;
  if (defaults) required = count - PyTuple_GET_SIZE(defaults);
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
        PyObject *fallback = defaults ? PyTuple_GET_ITEM(defaults, labels[i].slot - required) : Py_Ellipsis;
        PyTuple_SET_ITEM(ordered, labels[i].slot, Py_NewRef(fallback));
        continue;
      }
      Py_DECREF(ordered);
      return PyErr_Format(PyExc_TypeError, "%s() missing required argument '%s'", name, labels[i].name);
    }
  }
  PyObject *result = enter(target, ordered, body);
  Py_DECREF(ordered);
  return result;
}
