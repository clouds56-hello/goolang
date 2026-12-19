// The unversioned DLPack C ABI. Only consume dense CPU and CUDA
// tensors exported by the host's torch.Tensor implementation.
typedef struct {
  void *data;
  struct { int32_t type, index; } device;
  int32_t ndim;
  struct { uint8_t code, bits; uint16_t lanes; } dtype;
  int64_t *shape, *strides;
  uint64_t byte_offset;
} TensorView;

typedef struct DLManagedTensor {
  TensorView tensor;
  void *manager;
  void (*deleter)(struct DLManagedTensor *);
} DLManagedTensor;

typedef struct {
  void (*cpu)(uint64_t, void *, const void *const *, const double *);
  void (*sum)(uint64_t, uint64_t, void *, const void *const *, const double *);
  const char *device_name;
  void (*backward)(uint64_t, const void *, uint64_t, void *const *, const void *const *, const double *);
  const char *backward_name;
} Kernel;

typedef struct {
  TensorView view;
  uint64_t count;
  PyObject *shape, *dtype;
} TensorShape;

typedef struct {
  unsigned argc;
  PyObject *first, *stream, *type;
  TensorShape input, output;
  uint64_t width;
  const void *inputs[16];
  double scalars[16];
} TensorArgs;

static void tensor_error(PyObject *type, const char *message) {
  PyErr_SetString(type, message);
  py_error();
}

static PyObject *attribute(PyObject *value, const char *name) {
  return checked(PyObject_GetAttrString(value, name));
}

static bool numeric_argument(PyObject *value) {
  return PyFloat_CheckExact(value) || PyLong_CheckExact(value);
}

static bool tensor_arguments(PyObject *args) {
  for (Py_ssize_t i = 0; i < PyTuple_GET_SIZE(args); i++) {
    if (!numeric_argument(PyTuple_GET_ITEM(args, i))) return true;
  }
  return false;
}

static void release_tensor(PyObject *capsule) {
  DLManagedTensor *managed = PyCapsule_GetPointer(capsule, "goo.tensor");
  if (managed && managed->deleter) managed->deleter(managed);
}

// Give each consumed DLPack capsule a scope-owned reference. On any
// exceptional exit the same cleanup path invokes its deleter exactly once.
static TensorView *tensor_view(PyObject *tensor, PyObject *stream) {
  if (from_py_bool(attribute(tensor, "requires_grad"))) {
    tensor_error(PyExc_ValueError, "kernel inputs require detach() before an explicit update");
  }
  if (!from_py_bool(checked(PyObject_CallMethod(tensor, "is_contiguous", NULL)))) {
    tensor_error(PyExc_ValueError, "kernel inputs must be contiguous");
  }
  if (from_py_bool(checked(PyObject_CallMethod(tensor, "is_neg", NULL)))) {
    tensor_error(PyExc_ValueError, "resolve negative tensor views before a kernel call");
  }
  PyObject *capsule;
  if (stream) {
    // We enqueue the kernel on the same current stream. Inform the
    // caching allocator of this use even for inputs created elsewhere.
    checked(PyObject_CallMethod(tensor, "record_stream", "O", stream));
    PyObject *method = attribute(tensor, "__dlpack__");
    PyObject *kwargs = checked(Py_BuildValue("{s:i}", "stream", -1));
    capsule = checked(PyObject_Call(method, checked(PyTuple_New(0)), kwargs));
  } else {
    capsule = checked(PyObject_CallMethod(tensor, "__dlpack__", NULL));
  }
  DLManagedTensor *managed = PyCapsule_GetPointer(capsule, "dltensor");
  if (!managed) py_error();
  PyObject *owner = checked(PyCapsule_New(managed, "goo.tensor", NULL));
  if (PyCapsule_SetName(capsule, "used_dltensor") < 0) py_error();
  if (PyCapsule_SetDestructor(owner, release_tensor) < 0) py_error();
  return &managed->tensor;
}

static unsigned storage(const TensorView *v) {
  if (v->dtype.lanes == 1) {
    if (v->dtype.code == 2 && v->dtype.bits == 16) return 0;
    if (v->dtype.code == 4 && v->dtype.bits == 16) return 1;
    if (v->dtype.code == 2 && v->dtype.bits == 32) return 2;
    if (v->dtype.code == 2 && v->dtype.bits == 64) return 3;
  }
  tensor_error(PyExc_TypeError, "expected float16, bfloat16, float32 or float64 storage");
  return 0;
}

static uint64_t element_count(const TensorView *v) {
  require(v->ndim >= 0 && (!v->ndim || v->shape), "invalid tensor shape");
  uint64_t count = 1;
  for (int i = 0; i < v->ndim; i++) {
    require(v->shape[i] >= 0, "negative dimension");
    if (!v->shape[i]) return 0;
  }
  for (int i = v->ndim - 1; i >= 0; i--) {
    uint64_t n = (uint64_t)v->shape[i];
    if (v->strides && n != 1 && (uint64_t)v->strides[i] != count) {
      tensor_error(PyExc_ValueError, "kernel inputs must be contiguous");
    }
    require(count <= INT64_MAX / n, "tensor size overflow");
    count *= n;
  }
  return count;
}

static void *address(const TensorView *v, const TensorView *first, uint64_t count) {
  if (first->device.type != v->device.type || first->device.index != v->device.index) {
    tensor_error(PyExc_ValueError, "kernel tensors must be on the same device");
  }
  if (storage(first) != storage(v)) {
    tensor_error(PyExc_TypeError, "kernel tensors must have the same dtype");
  }
  if (v->ndim != first->ndim || element_count(v) != count ||
      (v->ndim && memcmp(v->shape, first->shape, v->ndim * sizeof(int64_t)))) {
    tensor_error(PyExc_ValueError, "kernel tensors must have the same shape");
  }
  if (!count) return NULL;
  uintptr_t base = (uintptr_t)v->data;
  require(base && v->byte_offset <= UINTPTR_MAX - base, "invalid tensor storage");
  uintptr_t start = base + v->byte_offset;
  unsigned width = v->dtype.bits / 8;
  require(start % width == 0 && count <= (UINTPTR_MAX - start) / width, "invalid tensor alignment or size");
  return (void *)start;
}

// Validate the Python type before calling any tensor protocol methods.
static PyObject *torch_for(PyObject *args) {
  for (Py_ssize_t i = 0; i < PyTuple_GET_SIZE(args); i++) {
    PyObject *value = PyTuple_GET_ITEM(args, i);
    if (numeric_argument(value)) continue;
    if (!PyObject_HasAttrString(value, "__dlpack__")) {
      tensor_error(PyExc_TypeError, "expected a torch.Tensor or numeric scalar");
    }
    return checked(PyImport_ImportModule("torch"));
  }
  trap("missing kernel tensor");
}

static void expect_tensor(PyObject *torch, PyObject *type, PyObject *value, bool grad) {
  if ((PyObject *)Py_TYPE(value) == type) return;
  if (grad && (PyObject *)Py_TYPE(value) == attribute(attribute(torch, "nn"), "Parameter")) return;
  expect_type(false, "torch.Tensor or numeric scalar", value);
}

static void tensor_inputs(TensorArgs *call, PyObject *torch, PyObject *args,
    const Kernel *kernels, bool supplied_output) {
  require(PyTuple_GET_SIZE(args) <= 16, "too many kernel arguments");
  bool grad = kernels[0].backward != NULL && !supplied_output;
  call->argc = (unsigned)PyTuple_GET_SIZE(args);
  call->type = attribute(torch, "Tensor");
  for (unsigned i = 0; i < call->argc; i++) {
    PyObject *value = PyTuple_GET_ITEM(args, i);
    if (numeric_argument(value)) {
      call->scalars[i] = PyFloat_AsDouble(value);
      if (PyErr_Occurred()) py_error();
      continue;
    }
    expect_tensor(torch, call->type, value, grad);
    if (grad) value = checked(PyObject_CallMethod(value, "detach", NULL));
    bool cuda = from_py_bool(attribute(value, "is_cuda"));
    if (call->first && cuda != (call->stream != NULL)) {
      tensor_error(PyExc_ValueError, "kernel tensors must be on the same device");
    }
    if (cuda && !call->first) {
#ifdef GOO_CUDA
      call->stream = checked(PyObject_CallMethod(attribute(torch, "cuda"), "current_stream", NULL));
      int same = PyObject_RichCompareBool(attribute(call->stream, "device"), attribute(value, "device"), Py_EQ);
      if (same < 0) py_error();
      require(same, "select the tensor's CUDA device before calling a kernel");
#else
      tensor_error(PyExc_RuntimeError, "rebuild this extension with --cuda for CUDA tensors");
#endif
    }
    if (!cuda && !from_py_bool(attribute(value, "is_cpu"))) {
      tensor_error(PyExc_ValueError, "kernel inputs must be CPU or CUDA tensors");
    }
    const TensorView *v = tensor_view(value, call->stream);
    if (v->device.type != (cuda ? 2 : 1)) {
      tensor_error(PyExc_ValueError, "unsupported DLPack device");
    }
    if (!call->first) {
      call->first = value;
      call->input.view = *v;
      call->input.count = element_count(v);
      call->input.shape = attribute(value, "shape");
    }
    call->inputs[i] = address(v, &call->input.view, call->input.count);
  }
  require(call->first, "missing kernel tensor");
  call->output = call->input;
  call->width = 1;
  if (kernels[0].sum) {
    TensorView *result = &call->output.view;
    if (!result->ndim) {
      tensor_error(PyExc_ValueError, "kernel sum requires a tensor with at least one dimension");
    }
    result->ndim--;
    result->strides = NULL;
    call->width = result->shape[result->ndim];
    // A zero-width input still has one output per row.
    call->output.count = element_count(result);
    call->output.shape = checked(PyTuple_GetSlice(call->input.shape, 0, result->ndim));
    if (result->dtype.bits == 16) {
      result->dtype.code = 2;
      result->dtype.bits = 32;
      call->output.dtype = attribute(torch, "float32");
    }
  }
}

static PyObject *tensor_output(TensorArgs *call, const TensorShape *desired, void **dst) {
  PyObject *output;
  if (desired->dtype) {
    PyObject *args = checked(PyTuple_Pack(1, desired->shape));
    PyObject *kwargs = checked(Py_BuildValue("{s:O}", "dtype", desired->dtype));
    output = checked(PyObject_Call(attribute(call->first, "new_empty"), args, kwargs));
  } else {
    output = checked(PyObject_CallMethod(call->first, "new_empty", "(O)", desired->shape));
  }
  expect_type((PyObject *)Py_TYPE(output) == call->type, "torch.Tensor", output);
  *dst = address(tensor_view(output, call->stream), &desired->view, desired->count);
  return output;
}

#ifdef GOO_CUDA
static void *cuda_stream(PyObject *stream) {
  void *handle = PyLong_AsVoidPtr(attribute(stream, "cuda_stream"));
  if (PyErr_Occurred()) py_error();
  return handle;
}
#endif

static void check_tangent(PyObject *unpack, PyObject *tensor) {
  PyObject *pair = checked(PyObject_CallOneArg(unpack, tensor));
  if (attribute(pair, "tangent") != Py_None) {
    tensor_error(PyExc_ValueError, "out does not support forward-mode gradients");
  }
}

static void *tensor_destination(TensorArgs *call, PyObject *torch,
    PyObject *args, PyObject *output, bool sum) {
  expect_type((PyObject *)Py_TYPE(output) == call->type, "torch.Tensor", output);
  if (from_py_bool(checked(PyObject_CallMethod(output, "is_inference", NULL)))) {
    tensor_error(PyExc_ValueError, "out needs a tensor with a version counter");
  }
  PyObject *autograd = attribute(torch, "autograd");
  PyObject *unpack = attribute(attribute(autograd, "forward_ad"), "unpack_dual");
  check_tangent(unpack, output);
  void *dst = NULL;
  bool reuse = false;
  for (unsigned i = 0; i < call->argc; i++) {
    PyObject *item = PyTuple_GET_ITEM(args, i);
    if (item == output) {
      if (sum) tensor_error(PyExc_ValueError, "a kernel sum needs a disjoint output");
      // This input has already passed layout, shape, device and dtype checks.
      dst = (void *)call->inputs[i];
      reuse = true;
    } else if (!numeric_argument(item)) {
      check_tangent(unpack, item);
    }
  }
  if (!reuse) {
    int same = PyObject_RichCompareBool(attribute(output, "device"), attribute(call->first, "device"), Py_EQ);
    if (same < 0) py_error();
    if (!same) tensor_error(PyExc_ValueError, "kernel tensors must be on the same device");
    dst = address(tensor_view(output, call->stream), &call->output.view, call->output.count);
  }

  // address() has checked each nonempty range for overflow. Distinct tensor
  // objects can cover identical memory without sharing version counters.
  uintptr_t start = (uintptr_t)dst;
  uintptr_t size = call->output.count * (call->output.view.dtype.bits / 8);
  uintptr_t bytes = call->input.count * (call->input.view.dtype.bits / 8);
  for (unsigned i = 0; i < call->argc && size && bytes; i++) {
    if (!call->inputs[i] || PyTuple_GET_ITEM(args, i) == output) continue;
    uintptr_t input = (uintptr_t)call->inputs[i];
    if (input < start + size && start < input + bytes) {
      tensor_error(PyExc_ValueError, "out overlaps a different input tensor");
    }
  }
  checked(PyObject_CallMethod(attribute(autograd, "graph"), "increment_version", "O", output));
  return dst;
}

static PyObject *tensor_call(PyObject *args, const Kernel *kernels, PyObject *output) {
  TensorArgs call = {0};
  if (output && (!tensor_arguments(args) || !PyObject_HasAttrString(output, "__dlpack__"))) {
    tensor_error(PyExc_TypeError, "out requires a tensor destination and at least one input tensor");
  }
  PyObject *torch = torch_for(args);
  tensor_inputs(&call, torch, args, kernels, output != NULL);
  void *dst = NULL;
  const Kernel *kernel = &kernels[storage(&call.input.view)];
  if (output) {
    output = checked(Py_NewRef(output));
    dst = tensor_destination(&call, torch, args, output, kernel->sum != NULL);
  } else {
    output = tensor_output(&call, &call.output, &dst);
  }
  if (!call.output.count) return output;
#ifdef GOO_CUDA
  if (call.stream) {
    void *params[3 + 16 * 2] = { &call.output.count };
    unsigned pos = 1;
    uint64_t threads = call.output.count;
    if (kernel->sum) {
      require(threads <= UINT64_MAX / 32, "tensor exceeds CUDA grid limit");
      threads *= 32;
      params[pos++] = &call.width;
    }
    params[pos++] = &dst;
    for (unsigned i = 0; i < call.argc; i++) {
      params[pos++] = &call.inputs[i];
      params[pos++] = &call.scalars[i];
    }
    launch_cuda(kernel->device_name, call.input.view.device.index,
      cuda_stream(call.stream), threads, params);
    return output;
  }
#endif
  Py_BEGIN_ALLOW_THREADS
  if (kernel->sum) {
    kernel->sum(call.output.count, call.width, dst, call.inputs, call.scalars);
  } else {
    kernel->cpu(call.input.count, dst, call.inputs, call.scalars);
  }
  Py_END_ALLOW_THREADS
  return output;
}
