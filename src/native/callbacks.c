// A Python function keeps its self tuple alive and exposes its references
// to the cyclic collector. Slots 0 to 2 hold imports, an opaque block
// image and callback defaults. The rest are the captured Python objects.
extern W gc_capture_callback(W, W);
extern W gc_restore_callback(W);
extern void gc_attach_callback(W, uintptr_t);
extern W goo_alloc(W);

static PyObject *callback_guard(PyObject *state, PyObject *args, PyCFunction body) {
  return guard_call(PyTuple_GET_ITEM(state, 0), state, args, body);
}

// A C function has a static text signature. On registrations with
// defaults, use a per-instance signature without formatting user values
// into source or changing the shared method definition.
static PyObject *replace_metadata(PyObject *owner, const char *name, PyObject *value) {
  PyObject *replace = checked(PyObject_GetAttrString(owner, "replace"));
  PyObject *empty = checked(PyTuple_New(0));
  PyObject *kwargs = checked(Py_BuildValue("{s:O}", name, value));
  PyObject *result = checked(PyObject_Call(replace, empty, kwargs));
  drop(kwargs);
  drop(empty);
  drop(replace);
  return result;
}

static PyObject *callback_signature(PyObject *callback, PyObject *defaults) {
  PyObject *inspect = checked(PyImport_ImportModule("inspect"));
  PyObject *signature = checked(PyObject_CallMethod(inspect, "signature", "O", callback));
  PyObject *parameters = checked(PyObject_GetAttrString(signature, "parameters"));
  PyObject *ordered = checked(PyMapping_Values(parameters));
  Py_ssize_t count = PyTuple_GET_SIZE(defaults);
  Py_ssize_t start = PyList_Size(ordered) - count;
  if (start < 0) {
    PyErr_SetString(PyExc_TypeError, "invalid Python callback signature");
    py_error();
  }
  for (Py_ssize_t i = 0; i < count; i++) {
    PyObject *parameter = PyList_GET_ITEM(ordered, start + i);
    PyObject *value = replace_metadata(parameter, "default", PyTuple_GET_ITEM(defaults, i));
    if (PyList_SetItem(ordered, start + i, transfer(value)) < 0) py_error();
  }
  PyObject *actual = replace_metadata(signature, "parameters", ordered);
  PyObject *functools = checked(PyImport_ImportModule("functools"));
  PyObject *wrapped = checked(PyObject_CallMethod(functools, "partial", "O", callback));
  if (PyObject_SetAttrString(wrapped, "__signature__", actual) < 0) py_error();
  drop(functools);
  drop(actual);
  drop(ordered);
  drop(parameters);
  drop(signature);
  drop(inspect);
  return wrapped;
}

static W py_callback(PyMethodDef *method, W closure, W size, const GooArg *args) {
  PyObject *defaults = size ? checked(PyTuple_New(size)) : checked(Py_NewRef(Py_None));
  for (W i = 0; i < size; i++) {
    PyObject *value = args[i].convert(args[i].value);
    PyTuple_SET_ITEM(defaults, i, transfer(value));
  }
  W image = gc_capture_callback(closure, GOO_ALLOC_LIMIT);
  if (!image) {
    PyErr_SetString(PyExc_OverflowError, "callback captures exceed the native object limit or contain native resources");
    py_error();
  }
  W *words = data(image);
  W count = words[1];
  PyObject *saved = checked(PyBytes_FromStringAndSize((char *)words, goo_size(image)));
  PyObject *state = checked(PyTuple_New(count + 3));
  PyTuple_SET_ITEM(state, 0, Py_NewRef(imports));
  PyTuple_SET_ITEM(state, 1, transfer(saved));
  PyTuple_SET_ITEM(state, 2, transfer(defaults));
  for (W i = 0; i < count; i++) {
    PyTuple_SET_ITEM(state, i + 3, Py_NewRef(py_get(words[i + 2])));
  }
  PyObject *function = checked(PyCFunction_NewEx(method, state, NULL));
  if (size && method->ml_doc) {
    PyObject *wrapped = callback_signature(function, defaults);
    drop(function);
    function = wrapped;
  }
  drop(state);
  return py_hold(transfer(function));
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
  for (Py_ssize_t i = 3; i < PyTuple_GET_SIZE(state); i++) {
    W handle;
    memcpy(&handle, bytes + (i - 1) * sizeof(W), sizeof(W));
    gc_attach_callback(handle, (uintptr_t)Py_NewRef(PyTuple_GET_ITEM(state, i)));
  }
  for (W i = 0; i < count; i++) {
    slots[i + 1] = py_hold(Py_NewRef(PyTuple_GET_ITEM(args, i)));
  }
  return slots;
}
