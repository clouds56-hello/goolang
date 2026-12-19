// A module owns one lazily constructed torch.autograd.Function subclass
// per differentiable export. Both static methods are compiled C callbacks.
// Keep them in module state so saved graphs keep the code and its CUDA
// module alive, including when backward runs on an autograd worker.
static PyObject *tensor_apply(PyObject *module, PyObject *args, const Kernel *kernels,
    const char *symbol, PyMethodDef *forward, PyMethodDef *backward) {
  PyObject *torch = torch_for(args);
  PyObject *type = attribute(torch, "Tensor");
  bool needs_grad = false;
  for (Py_ssize_t i = 0; i < PyTuple_GET_SIZE(args); i++) {
    PyObject *value = PyTuple_GET_ITEM(args, i);
    if (numeric_argument(value)) continue;
    expect_tensor(torch, type, value, true);
    if (from_py_bool(attribute(value, "requires_grad"))) needs_grad = true;
  }
  if (!needs_grad || !from_py_bool(checked(PyObject_CallMethod(torch, "is_grad_enabled", NULL)))) {
    return tensor_call(args, kernels, NULL);
  }

  PyObject *key = checked(PyUnicode_FromFormat("$goo.grad.%s", symbol));
  PyObject *apply = PyDict_GetItemWithError(imports, key);
  if (!apply) {
    if (PyErr_Occurred()) py_error();
    PyObject *base = attribute(attribute(torch, "autograd"), "Function");
    PyObject *name = checked(PyUnicode_FromFormat("Goo_%s", symbol));
    PyObject *bases = checked(PyTuple_Pack(1, base));
    PyObject *mod_name = checked(PyModule_GetNameObject(module));
    PyObject *f = checked(PyCFunction_NewEx(forward, module, mod_name));
    PyObject *b = checked(PyCFunction_NewEx(backward, module, mod_name));
    PyObject *methods = checked(Py_BuildValue("{s:O,s:O,s:O}",
      "__module__", mod_name,
      "forward", checked(PyStaticMethod_New(f)),
      "backward", checked(PyStaticMethod_New(b))));
    PyObject *cls = checked(PyObject_CallFunctionObjArgs((PyObject *)Py_TYPE(base),
      name, bases, methods, NULL));
    apply = attribute(cls, "apply");
    if (PyDict_SetItem(imports, key, apply) < 0) py_error();
  }
  return checked(PyObject_CallObject(apply, args));
}

// Save original tensors through PyTorch, so its version counters and
// saved-tensor hooks remain effective. Only scalar values live on ctx.
static PyObject *tensor_forward(PyObject *args, unsigned count, const Kernel *kernels) {
  arity(args, 1 + count);
  PyObject *ctx = PyTuple_GET_ITEM(args, 0);
  PyObject *values = checked(PyTuple_GetSlice(args, 1, 1 + count));
  PyObject *result = tensor_call(values, kernels, NULL);
  PyObject *scalars = checked(PyTuple_New(count));
  unsigned size = 0;
  for (unsigned i = 0; i < count; i++) {
    PyObject *value = PyTuple_GET_ITEM(values, i);
    bool numeric = numeric_argument(value);
    PyTuple_SET_ITEM(scalars, i, Py_NewRef(numeric ? value : Py_None));
    if (!numeric) size++;
  }
  PyObject *tensors = checked(PyTuple_New(size));
  for (unsigned i = 0, j = 0; i < count; i++) {
    if (PyTuple_GET_ITEM(scalars, i) == Py_None) {
      PyTuple_SET_ITEM(tensors, j++, Py_NewRef(PyTuple_GET_ITEM(values, i)));
    }
  }
  if (PyObject_SetAttrString(ctx, "_goo_scalars", scalars) < 0) py_error();
  checked(PyObject_CallObject(attribute(ctx, "save_for_backward"), tensors));
  return result;
}

static PyObject *tensor_restore(PyObject *ctx, unsigned count) {
  PyObject *scalars = attribute(ctx, "_goo_scalars");
  PyObject *tensors = attribute(ctx, "saved_tensors");
  require(PyTuple_Check(scalars) && PyTuple_GET_SIZE(scalars) == count &&
    PyTuple_Check(tensors), "invalid saved kernel inputs");
  PyObject *values = checked(PyTuple_New(count));
  Py_ssize_t j = 0;
  for (unsigned i = 0; i < count; i++) {
    PyObject *value = PyTuple_GET_ITEM(scalars, i);
    if (value == Py_None) {
      require(j < PyTuple_GET_SIZE(tensors), "missing saved kernel input");
      value = PyTuple_GET_ITEM(tensors, j++);
      require(!numeric_argument(value), "invalid saved kernel tensor");
    } else {
      require(numeric_argument(value), "invalid saved kernel scalar");
    }
    PyTuple_SET_ITEM(values, i, Py_NewRef(value));
  }
  require(j == PyTuple_GET_SIZE(tensors), "extra saved kernel inputs");
  return values;
}

// A sum often supplies a zero-stride expansion of one value. Keep that
// gradient on its device and read it with index zero in every lane.
static const void *tensor_seed(TensorArgs *call, PyObject *torch, PyObject *grad, uint64_t *group) {
  expect_tensor(torch, call->type, grad, true);
  PyObject *value = checked(PyObject_CallMethod(grad, "detach", NULL));
  if (from_py_bool(attribute(value, "is_cuda")) != (call->stream != NULL)) {
    tensor_error(PyExc_ValueError, "upstream gradient must be on the same device");
  }
  if (from_py_bool(checked(PyObject_CallMethod(value, "is_neg", NULL)))) {
    value = checked(PyObject_CallMethod(value, "resolve_neg", NULL));
  }
  TensorView expected = call->output.view;
  uint64_t count = call->output.count;
  if (!from_py_bool(checked(PyObject_CallMethod(value, "is_contiguous", NULL)))) {
    PyObject *strides = checked(PyObject_CallMethod(value, "stride", NULL));
    require(PyTuple_Check(strides), "invalid upstream gradient strides");
    bool single = true;
    for (Py_ssize_t i = 0; i < PyTuple_GET_SIZE(strides); i++) {
      if (from_py_bool(PyTuple_GET_ITEM(strides, i))) single = false;
    }
    if (single && count) {
      int same = PyObject_RichCompareBool(attribute(value, "shape"), call->output.shape, Py_EQ);
      if (same < 0) py_error();
      require(same, "invalid upstream gradient shape");
      PyObject *empty = checked(PyTuple_New(0));
      value = checked(PyObject_CallMethod(value, "as_strided", "OO", empty, empty));
      expected.ndim = 0;
      expected.shape = NULL;
      count = 1;
      *group = 0;
    } else {
      value = checked(PyObject_CallMethod(value, "contiguous", NULL));
    }
  }
  return address(tensor_view(value, call->stream), &expected, count);
}

static void run_backward(TensorArgs *call, const Kernel *kernel, const void *seed,
    uint64_t group, void **gradients) {
  if (!call->input.count) return;
#ifdef GOO_CUDA
  if (call->stream) {
    void *params[3 + 16 * 3] = { &call->input.count, &seed, &group };
    for (unsigned i = 0; i < call->argc; i++) {
      params[3 + i * 3] = &gradients[i];
      params[4 + i * 3] = &call->inputs[i];
      params[5 + i * 3] = &call->scalars[i];
    }
    launch_cuda(kernel->backward_name, call->input.view.device.index,
      cuda_stream(call->stream), call->input.count, params);
    return;
  }
#endif
  Py_BEGIN_ALLOW_THREADS
  kernel->backward(call->input.count, seed, group, gradients, call->inputs, call->scalars);
  Py_END_ALLOW_THREADS
}

static PyObject *tensor_backward(PyObject *args, unsigned count, const Kernel *kernels) {
  arity(args, 2);
  PyObject *ctx = PyTuple_GET_ITEM(args, 0);
  PyObject *torch = checked(PyImport_ImportModule("torch"));
  if (from_py_bool(checked(PyObject_CallMethod(torch, "is_grad_enabled", NULL)))) {
    tensor_error(PyExc_RuntimeError, "Goo kernels only support first-order gradients");
  }
  PyObject *needs = attribute(ctx, "needs_input_grad");
  require(PyTuple_Check(needs) && PyTuple_GET_SIZE(needs) == count, "invalid kernel gradient mask");
  PyObject *values = tensor_restore(ctx, count);
  TensorArgs call = {0};
  tensor_inputs(&call, torch, values, kernels, false);
  uint64_t group = call.width;
  const void *seed = call.input.count
    ? tensor_seed(&call, torch, PyTuple_GET_ITEM(args, 1), &group)
    : NULL;
  PyObject *result = checked(PyTuple_New(count));
  void *gradients[16] = {0};
  for (unsigned i = 0; i < count; i++) {
    if (PyTuple_GET_ITEM(needs, i) == Py_True) {
      require(!numeric_argument(PyTuple_GET_ITEM(values, i)), "a scalar cannot request a gradient");
      PyObject *output = tensor_output(&call, &call.input, &gradients[i]);
      PyTuple_SET_ITEM(result, i, transfer(output));
    } else {
      PyTuple_SET_ITEM(result, i, Py_NewRef(Py_None));
    }
  }
  run_backward(&call, &kernels[storage(&call.input.view)], seed, group, gradients);
  return result;
}
