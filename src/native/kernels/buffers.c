// A buffer out= call uses the compiled CPU entry point without
// importing torch or allocating a Goo value. Keep all Py_buffer records
// at stable addresses through the last load and store, including on errors.
typedef struct {
  Py_buffer views[17]; // At most sixteen inputs and one destination.
  unsigned held;
} BufferExports;

static Py_buffer *kernel_view(BufferExports *exports, PyObject *value, bool writable) {
  Py_buffer *view = &exports->views[exports->held];
  int flags = PyBUF_FORMAT | PyBUF_C_CONTIGUOUS;
  if (writable) flags |= PyBUF_WRITABLE;
  if (PyObject_GetBuffer(value, view, flags) < 0) return NULL;
  exports->held++;
  if (writable && view->readonly) {
    PyErr_SetString(PyExc_BufferError, "kernel output must be writable");
    return NULL;
  }
  if (view->suboffsets || view->ndim < 0 || view->ndim > PyBUF_MAX_NDIM ||
      (view->ndim && !view->shape) || view->itemsize <= 0 || view->len < 0) {
    PyErr_SetString(PyExc_ValueError, "invalid kernel buffer layout");
    return NULL;
  }
  Py_ssize_t size = view->itemsize;
  for (int i = 0; i < view->ndim; i++) {
    Py_ssize_t n = view->shape[i];
    if (n < 0 || (n && size > PY_SSIZE_T_MAX / n)) {
      PyErr_SetString(PyExc_ValueError, "invalid kernel buffer shape");
      return NULL;
    }
    size *= n;
  }
  if (size != view->len || !PyBuffer_IsContiguous(view, 'C')) {
    PyErr_SetString(PyExc_ValueError, "expected a C-contiguous kernel buffer");
    return NULL;
  }
  return view;
}

// Match DLPack storage and require native byte order for direct access.
// There is no simple bfloat16 code in the buffer protocol.
static int buffer_storage(const Py_buffer *view) {
  const char *p = view->format;
  const char order = __BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__ ? '<' : '>';
  if (p && (*p == '@' || *p == '=' || *p == order)) p++;
  int format = -1;
  if (p && *p && !p[1]) {
    if (*p == 'e' && view->itemsize == 2) format = 0;
    if (*p == 'f' && view->itemsize == 4) format = 2;
    if (*p == 'd' && view->itemsize == 8) format = 3;
  }
  uintptr_t ptr = (uintptr_t)view->buf;
  if (format < 0) {
    PyErr_SetString(PyExc_TypeError, "expected a native float16, float32 or float64 buffer");
  } else if (view->len && (!ptr || (uintptr_t)view->len > UINTPTR_MAX - ptr || ptr % view->itemsize)) {
    PyErr_SetString(PyExc_ValueError, "invalid kernel buffer address or alignment");
    return -1;
  }
  return format;
}

static bool buffer_shape(const Py_buffer *view, const Py_buffer *input, bool sum) {
  if (view->ndim != input->ndim - (int)sum) return false;
  for (int i = 0; i < view->ndim; i++) {
    if (view->shape[i] != input->shape[i]) return false;
  }
  return true;
}

static bool buffer_overlap(const Py_buffer *a, const Py_buffer *b) {
  if (!a->len || !b->len) return false;
  uintptr_t x = (uintptr_t)a->buf, y = (uintptr_t)b->buf;
  return x < y + b->len && y < x + a->len;
}

static PyObject *run_buffers(BufferExports *exports, PyObject *args, PyObject *output,
  unsigned argc, const Kernel *kernels) {
  const void *inputs[16] = {0};
  double scalars[16] = {0};
  const Py_buffer *first = NULL;
  int format = -1;
  for (unsigned i = 0; i < argc; i++) {
    PyObject *value = PyTuple_GET_ITEM(args, i);
    if (numeric_argument(value)) {
      scalars[i] = PyFloat_AsDouble(value);
      if (PyErr_Occurred()) return NULL;
      continue;
    }
    Py_buffer *view = kernel_view(exports, value, false);
    if (!view) return NULL;
    int index = buffer_storage(view);
    if (index < 0) return NULL;
    if (!first) {
      first = view;
      format = index;
    } else if (index != format) {
      return PyErr_Format(PyExc_TypeError, "kernel input buffers must have the same format");
    } else if (!buffer_shape(view, first, false)) {
      return PyErr_Format(PyExc_ValueError, "kernel input buffers must have the same shape");
    }
    inputs[i] = view->buf;
  }
  if (!first) return PyErr_Format(PyExc_TypeError, "out requires at least one input buffer");
  const Kernel *kernel = &kernels[format];
  bool sum = kernel->sum != NULL;
  if (sum && !first->ndim) return PyErr_Format(PyExc_ValueError, "a sum needs at least one axis");
  Py_buffer *dst = kernel_view(exports, output, true);
  if (!dst) return NULL;
  int result = buffer_storage(dst);
  if (result < 0) return NULL;
  if (result != (sum && format == 0 ? 2 : format)) {
    return PyErr_Format(PyExc_TypeError, "incorrect kernel output buffer format");
  }
  if (!buffer_shape(dst, first, sum)) {
    return PyErr_Format(PyExc_ValueError, "incorrect kernel output buffer shape");
  }
  for (unsigned i = 0; i + 1 < exports->held; i++) {
    if (buffer_overlap(dst, &exports->views[i])) {
      return PyErr_Format(PyExc_ValueError, "kernel output must not overlap an input buffer");
    }
  }
  uint64_t count = dst->len / dst->itemsize;
  if (sum) kernel->sum(count, first->shape[first->ndim - 1], dst->buf, inputs, scalars);
  else if (count) kernel->cpu(count, dst->buf, inputs, scalars);
  return Py_NewRef(output);
}

static PyObject *kernel_out(PyObject *module, PyObject *args, PyObject *kwargs,
    unsigned argc, const Kernel *kernels, PyCFunction tensor_body) {
  PyObject *output = PyDict_GetItemString(kwargs, "out");
  if (!output || PyDict_GET_SIZE(kwargs) != 1 || PyTuple_GET_SIZE(args) != argc) {
    return PyErr_Format(PyExc_TypeError, "expected %u positional inputs and only the out keyword", argc);
  }
  // NumPy supports both protocols. Give buffers priority and keep the
  // destination alive before running any user-defined Python code.
  if (!PyObject_CheckBuffer(output)) {
    PyObject *pair = PyTuple_Pack(2, args, output);
    if (!pair) return NULL;
    PyObject *result = guard(module, pair, tensor_body);
    Py_DECREF(pair);
    return result;
  }
  BufferExports exports = {0};
  Py_INCREF(output);
  PyObject *result = run_buffers(&exports, args, output, argc, kernels);
  // Releasing an export can run Python code, including another Goo call.
  PyObject *error = result ? NULL : PyErr_GetRaisedException();
  while (exports.held) PyBuffer_Release(&exports.views[--exports.held]);
  Py_DECREF(output);
  if (error) PyErr_SetRaisedException(error);
  return result;
}
