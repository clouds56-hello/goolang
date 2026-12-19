// Load the CUDA driver only for a CUDA tensor call. The extension can
// be built and imported without an installed CUDA SDK or driver.
#define GOO_CUDA 1
#include <dlfcn.h>

typedef struct CUctx_st *Context;
typedef struct CUmod_st *DeviceModule;
typedef struct CUfunc_st *DeviceFunction;
typedef struct CUstream_st *DeviceStream;

typedef struct {
  void *library;
  Context context;
  DeviceModule module;
  bool retained;
  int ordinal;
  int (*init)(unsigned);
  int (*current)(Context *);
  int (*device)(int *);
  int (*retain_primary)(Context *, int);
  int (*release_primary)(int);
  int (*push_context)(Context);
  int (*pop_context)(Context *);
  int (*load)(DeviceModule *, const void *);
  int (*unload)(DeviceModule);
  int (*function)(DeviceFunction *, DeviceModule, const char *);
  int (*launch)(DeviceFunction, unsigned, unsigned, unsigned, unsigned, unsigned, unsigned,
    unsigned, DeviceStream, void **, void **);
  int (*describe)(int, const char **);
} Driver;

static void cuda_check(Driver *driver, int status, const char *operation) {
  if (!status) return;
  const char *detail = NULL;
  driver->describe(status, &detail);
  PyErr_Format(PyExc_RuntimeError, "CUDA %s failed (%d): %s", operation,
    status, detail ? detail : "unknown driver error");
  py_error();
}

static void release_driver(PyObject *capsule) {
  Driver *driver = PyCapsule_GetPointer(capsule, "goo.cuda");
  if (!driver) return;
  if (driver->module && !driver->push_context(driver->context)) {
    Context previous;
    driver->unload(driver->module);
    driver->pop_context(&previous);
  }
  if (driver->retained) driver->release_primary(driver->ordinal);
  if (driver->library) dlclose(driver->library);
  PyMem_Free(driver);
}

static void *driver_symbol(Driver *driver, const char *name) {
  void *symbol = dlsym(driver->library, name);
  if (!symbol) {
    PyErr_Format(PyExc_RuntimeError, "CUDA driver is missing %s", name);
    py_error();
  }
  return symbol;
}

static Driver *cuda_driver(int device) {
  char key[48];
  snprintf(key, sizeof(key), "$goo.cuda.%d", device);
  PyObject *capsule = PyDict_GetItemString(imports, key);
  Driver *driver;
  if (!capsule) {
    driver = PyMem_Calloc(1, sizeof(Driver));
    if (!driver) {
      PyErr_NoMemory();
      py_error();
    }
    capsule = PyCapsule_New(driver, "goo.cuda", release_driver);
    if (!capsule) {
      PyMem_Free(driver);
      py_error();
    }
    checked(capsule);
    driver->library = dlopen("libcuda.so.1", RTLD_NOW | RTLD_LOCAL);
    if (!driver->library) {
      PyErr_Format(PyExc_RuntimeError, "cannot load CUDA driver: %s", dlerror());
      py_error();
    }
    driver->describe = driver_symbol(driver, "cuGetErrorString");
    driver->init = driver_symbol(driver, "cuInit");
    driver->current = driver_symbol(driver, "cuCtxGetCurrent");
    driver->device = driver_symbol(driver, "cuCtxGetDevice");
    driver->retain_primary = driver_symbol(driver, "cuDevicePrimaryCtxRetain");
    driver->release_primary = driver_symbol(driver, "cuDevicePrimaryCtxRelease_v2");
    driver->push_context = driver_symbol(driver, "cuCtxPushCurrent_v2");
    driver->pop_context = driver_symbol(driver, "cuCtxPopCurrent_v2");
    driver->load = driver_symbol(driver, "cuModuleLoadData");
    driver->unload = driver_symbol(driver, "cuModuleUnload");
    driver->function = driver_symbol(driver, "cuModuleGetFunction");
    driver->launch = driver_symbol(driver, "cuLaunchKernel");
    cuda_check(driver, driver->init(0), "initialization");
    cuda_check(driver, driver->current(&driver->context), "context query");
    if (driver->context) {
      int current;
      cuda_check(driver, driver->device(&current), "device query");
      require(device == current, "select the tensor's CUDA device before calling a kernel");
    } else {
      cuda_check(driver, driver->retain_primary(&driver->context, device), "primary context");
      driver->ordinal = device;
      driver->retained = true;
    }
    if (PyDict_SetItemString(imports, key, capsule) < 0) py_error();
  } else {
    driver = PyCapsule_GetPointer(capsule, "goo.cuda");
    if (!driver) py_error();
  }
  return driver;
}

static void launch_cuda(const char *name, int device, void *stream, uint64_t n, void **params) {
  const unsigned threads = 256;
  require(n <= (uint64_t)INT_MAX * threads, "tensor exceeds CUDA grid limit");
  Driver *driver = cuda_driver(device);
  // A PyTorch autograd worker can have a current stream but no context
  // bound to its CPU thread. Restore the thread's previous state before
  // translating any driver failure into a Python exception.
  Context context;
  cuda_check(driver, driver->current(&context), "context query");
  require(!context || context == driver->context, "select the tensor's CUDA context before calling a kernel");
  if (!context) cuda_check(driver, driver->push_context(driver->context), "context push");
  int status = 0;
  const char *operation = "PTX loading";
  if (!driver->module) {
    DeviceModule module;
    status = driver->load(&module, device_ptx);
    if (!status) driver->module = module;
  }
  DeviceFunction function;
  if (!status) {
    operation = "entry lookup";
    status = driver->function(&function, driver->module, name);
  }
  if (!status) {
    operation = "kernel launch";
    unsigned blocks = (unsigned)((n + threads - 1) / threads);
    status = driver->launch(function, blocks, 1, 1, threads, 1, 1, 0, stream, params, NULL);
  }
  if (!context) {
    Context popped;
    cuda_check(driver, driver->pop_context(&popped), "context pop");
  }
  cuda_check(driver, status, operation);
}
