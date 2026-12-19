// A checked return is a live PyObject in the caller's frame. Inspect
// exact built-in types before invoking any scalar conversion.
static PyObject *exact_result(W ref, PyTypeObject *expected, const char *message) {
  PyObject *value = py_get(ref);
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
