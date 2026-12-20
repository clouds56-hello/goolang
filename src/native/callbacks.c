// A Python function keeps its self tuple alive and exposes its references
// to the cyclic collector. Slots 0 and 1 hold imports and an opaque block
// image. The rest are the actual Python objects captured by the closure.
extern W gc_capture_callback(W, W);
extern W gc_restore_callback(W);
extern void gc_attach_callback(W, uintptr_t);
extern W goo_alloc(W);

static PyObject *callback_guard(PyObject *state, PyObject *args, PyCFunction body) {
  return guard_call(PyTuple_GET_ITEM(state, 0), state, args, body);
}

static W py_callback(PyMethodDef *method, W closure) {
  W image = gc_capture_callback(closure, GOO_ALLOC_LIMIT);
  if (!image) {
    PyErr_SetString(PyExc_OverflowError, "callback captures exceed the native object limit");
    py_error();
  }
  W *words = data(image);
  W count = words[1];
  PyObject *saved = checked(PyBytes_FromStringAndSize((char *)words, goo_size(image)));
  PyObject *state = checked(PyTuple_New(count + 2));
  PyTuple_SET_ITEM(state, 0, Py_NewRef(imports));
  PyTuple_SET_ITEM(state, 1, transfer(saved));
  for (W i = 0; i < count; i++) {
    PyTuple_SET_ITEM(state, i + 2, Py_NewRef(py_get(words[i + 2])));
  }
  PyObject *function = PyCFunction_NewEx(method, state, NULL);
  drop(state);
  return py_hold(function);
}

// The image is immutable and belongs to this loaded artifact. Install it
// before any argument allocations, with the closure rooted in slot zero.
static W *callback_inputs(PyObject *state, PyObject *args, W count) {
  arity(args, count);
  W *slots = gc_enter(1 + count);
  PyObject *saved = PyTuple_GET_ITEM(state, 1);
  W length = checked_size(PyBytes_GET_SIZE(saved));
  W copy = goo_alloc(length);
  const char *bytes = PyBytes_AS_STRING(saved);
  memcpy(data(copy), bytes, length);
  slots[0] = gc_restore_callback(copy);
  for (Py_ssize_t i = 2; i < PyTuple_GET_SIZE(state); i++) {
    W handle;
    memcpy(&handle, bytes + i * sizeof(W), sizeof(W));
    gc_attach_callback(handle, (uintptr_t)Py_NewRef(PyTuple_GET_ITEM(state, i)));
  }
  for (W i = 0; i < count; i++) {
    slots[i + 1] = py_hold(Py_NewRef(PyTuple_GET_ITEM(args, i)));
  }
  return slots;
}
