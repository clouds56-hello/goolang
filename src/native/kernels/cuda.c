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
  int (*init)(unsigned);
  int (*current)(Context *);
  int (*device)(int *);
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
    driver->push_context = driver_symbol(driver, "cuCtxPushCurrent_v2");
    driver->pop_context = driver_symbol(driver, "cuCtxPopCurrent_v2");
    driver->load = driver_symbol(driver, "cuModuleLoadData");
    driver->unload = driver_symbol(driver, "cuModuleUnload");
    driver->function = driver_symbol(driver, "cuModuleGetFunction");
    driver->launch = driver_symbol(driver, "cuLaunchKernel");
    cuda_check(driver, driver->init(0), "initialization");
    cuda_check(driver, driver->current(&driver->context), "context query");
    require(driver->context != NULL, "no current CUDA context");
    int current;
    cuda_check(driver, driver->device(&current), "device query");
    require(device == current, "select the tensor's CUDA device before calling a kernel");
    cuda_check(driver, driver->load(&driver->module, device_ptx), "PTX loading");
    if (PyDict_SetItemString(imports, key, capsule) < 0) py_error();
  } else {
    driver = PyCapsule_GetPointer(capsule, "goo.cuda");
    if (!driver) py_error();
    Context context;
    cuda_check(driver, driver->current(&context), "context query");
    require(context == driver->context, "select the tensor's CUDA context before calling a kernel");
  }
  return driver;
}

static void launch_cuda(const char *name, int device, void *stream, uint64_t n,
    void *dst, unsigned argc, const void **inputs, double *scalars) {
  const unsigned threads = 256;
  require(n <= (uint64_t)INT_MAX * threads, "tensor exceeds CUDA grid limit");
  Driver *driver = cuda_driver(device);
  DeviceFunction function;
  cuda_check(driver, driver->function(&function, driver->module, name), "entry lookup");
  void *params[2 + 16 * 2] = { &n, &dst };
  for (unsigned i = 0; i < argc; i++) {
    params[2 + i * 2] = &inputs[i];
    params[3 + i * 2] = &scalars[i];
  }
  unsigned blocks = (unsigned)((n + threads - 1) / threads);
  cuda_check(driver, driver->launch(function, blocks, 1, 1, threads, 1, 1,
    0, stream, params, NULL), "kernel launch");
}
