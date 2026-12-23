// The caller roots the Python result or its containing sequence.
static PyObject *exact_result(PyObject *value, PyTypeObject *expected, const char *message) {
  if (!Py_IS_TYPE(value, expected)) {
    PyErr_SetString(PyExc_TypeError, message);
    py_error();
  }
  return value;
}

static void result_limit(Py_ssize_t length, Py_ssize_t limit) {
  if (length < 0) py_error();
  if (length > limit) {
    PyErr_SetString(PyExc_OverflowError, "scalar value exceeds the resource limit");
    py_error();
  }
}

static W result_i32(PyObject *value) {
  int overflow = 0;
  long number = PyLong_AsLongAndOverflow(value, &overflow);
  if (PyErr_Occurred()) py_error();
  if (overflow || number < INT32_MIN || number > INT32_MAX) {
    PyErr_SetString(PyExc_OverflowError, "integer outside the i32 range");
    py_error();
  }
  return (W)number;
}

static W result_integer(PyObject *value) {
  PyObject *width = checked(PyObject_CallMethod(value, "bit_length", NULL));
  Py_ssize_t bits = PyLong_AsSsize_t(width);
  drop(width);
  result_limit(bits, 8 * GOO_RESULT_LIMIT);
  return from_py_int(value);
}

static W result_text(PyObject *value) {
  Py_ssize_t length;
  const char *text = PyUnicode_AsUTF8AndSize(value, &length);
  if (!text) py_error();
  result_limit(length, GOO_RESULT_LIMIT);
  return buffer(text, (W)length);
}

static W result_bytes(PyObject *value) {
  bool immutable = PyBytes_CheckExact(value);
  Py_ssize_t length = immutable ? PyBytes_GET_SIZE(value) : PyByteArray_GET_SIZE(value);
  result_limit(length, GOO_RESULT_LIMIT);
  const char *raw = immutable ? PyBytes_AS_STRING(value) : PyByteArray_AS_STRING(value);
  return buffer(raw, (W)length);
}

static W result_range(PyObject *value) {
  const char *fields[] = {"start", "stop", "step"};
  W args[3];
  for (int i = 0; i < 3; i++) {
    PyObject *item = checked(PyObject_GetAttrString(value, fields[i]));
    args[i] = result_i32(item);
    drop(item);
  }
  return eval(GOO_RESULT_RANGE, args[0], args[1], args[2], INT32_MAX);
}

static W result_view(PyObject *value) {
  // Ask Python to reject a released view before inspecting its buffer.
  if (PyObject_Length(value) < 0) py_error();
  Py_buffer *view = PyMemoryView_GET_BUFFER(value);
  if (view->ndim != 1 || !view->format || strcmp(view->format, "B") != 0) {
    PyErr_SetString(PyExc_TypeError, "expected a one-dimensional unsigned byte view");
    py_error();
  }
  result_limit(view->len, GOO_RESULT_LIMIT);
  W readonly = view->readonly;
  // Gather strided views in logical order, preserving writability.
  PyObject *octets = checked(PyObject_Bytes(value));
  W *root = gc_enter(1);
  root[0] = result_bytes(octets);
  drop(octets);
  W result = eval(GOO_RESULT_VIEW, root[0], readonly, 0, INT32_MAX);
  gc_leave();
  return result;
}
