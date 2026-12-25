// This translation unit is included only in programs that opt in to
// CPython. The interpreter and the Goo heap run on the same thread.
#if PY_MAJOR_VERSION != 3 || PY_MINOR_VERSION < 12 || PY_MINOR_VERSION > 14
#error Goo native Python hosting requires CPython 3.12, 3.13 or 3.14
#endif

extern W gc_foreign(uintptr_t);
extern uintptr_t gc_foreign_value(W);
extern uintptr_t gc_take_released(void);
extern uintptr_t gc_take_foreign(W);
extern W gc_poll_foreign(void);
static _Thread_local PyObject *imports;

// Clear the slot before a finalizer can call back into the module.
static void py_clear(W *slot) {
  W handle = *slot;
  *slot = 0;
  PyObject *value = (PyObject *)gc_take_foreign(handle);
  require(value != NULL, "invalid temporary Python handle");
  Py_DECREF(value);
}

static void py_release(void) {
  uintptr_t value;
  while ((value = gc_take_released())) Py_DECREF((PyObject *)value);
}

#if defined(GOO_EXTENSION) || defined(GOO_CONTEXTS) || defined(GOO_CALLBACKS)
typedef struct Temporaries {
  struct Temporaries *outer;
  PyObject **temporary;
  size_t length, capacity;
} Temporaries;

static _Thread_local Temporaries *pending;

static void push_temporaries(Temporaries *items) {
  items->outer = pending;
  pending = items;
}

static void free_temporaries(void) {
  Temporaries *items = pending;
  pending = items->outer;
  while (items->length) Py_DECREF(items->temporary[--items->length]);
  PyMem_Free(items->temporary);
  items->temporary = NULL;
  items->capacity = 0;
}

// Keep track of new references while constructing arguments and results.
// A Python exception may interrupt any nested conversion. References
// transferred to a container, the Goo GC or the caller leave this set.
static PyObject *checked(PyObject *value) {
  if (!value) py_error();
  if (!pending) return value;
  if (pending->length == pending->capacity) {
    size_t capacity = pending->capacity ? pending->capacity * 2 : 16;
    PyObject **items = PyMem_Realloc(pending->temporary, capacity * sizeof(PyObject *));
    if (!items) {
      Py_DECREF(value);
      PyErr_NoMemory();
      py_error();
    }
    pending->temporary = items;
    pending->capacity = capacity;
  }
  pending->temporary[pending->length++] = value;
  return value;
}

static PyObject *transfer(PyObject *value) {
  if (!pending) return value;
  for (size_t i = pending->length; i; i--) {
    if (pending->temporary[i - 1] == value) {
      pending->temporary[i - 1] = pending->temporary[--pending->length];
      return value;
    }
  }
  trap("invalid Python reference transfer");
}

#else
static PyObject *checked(PyObject *value) {
  if (!value) py_error();
  return value;
}

static PyObject *transfer(PyObject *value) {
  return value;
}
#endif

#ifndef GOO_EXTENSION
static int py_done(void) {
  if (!Py_IsInitialized()) return 0;
  goo_reset();
  py_release();
  Py_CLEAR(imports);
  return Py_FinalizeEx() < 0 ? 120 : 0;
}

_Noreturn static void py_error(void) {
#ifdef GOO_CONTEXTS
  if (active_context) py_raise_context();
#endif
#ifdef GOO_CALLBACKS
  if (scope) py_escape();
#endif
  if (PyErr_Occurred()) PyErr_Print();
  py_done();
  exit(1);
}

static void py_start(int argc, char **argv) {
  PyConfig config;
  PyConfig_InitPythonConfig(&config);
  config.parse_argv = 0;
  config.safe_path = 1;
  const char *python = getenv("GOO_PYTHON");
  PyStatus status = PyConfig_SetBytesString(&config, &config.program_name,
    python && *python ? python : "python3");
  if (!PyStatus_Exception(status)) status = PyConfig_SetBytesArgv(&config, argc, argv);
  if (!PyStatus_Exception(status)) status = Py_InitializeFromConfig(&config);
  PyConfig_Clear(&config);
  if (PyStatus_Exception(status)) Py_ExitStatusException(status);
  imports = checked(PyDict_New());
}
#endif

static void drop(PyObject *value) {
  Py_DECREF(transfer(value));
}

// Match IMPORT_NAME and the nonempty from-list used by the bytecode
// backend. A member can be an attribute or a lazily imported submodule.
static void py_bind(const char *path, const char *module, const char *member) {
  PyObject *value;
  if (member) {
    PyObject *names = checked(Py_BuildValue("(s)", member));
    PyObject *parent = PyImport_ImportModuleLevel(module, NULL, NULL, names, 0);
    drop(names);
    value = PyObject_GetAttrString(checked(parent), member);
    drop(parent);
  } else {
    value = PyImport_ImportModule(module);
  }
  int status = PyDict_SetItemString(imports, path, checked(value));
  drop(value);
  if (status < 0) py_error();
}

// py_hold consumes a new reference. py_get borrows the live reference
// held by the Goo handle. A collection can enqueue Python destructors,
// which run here after returning from the Rust allocator.
static W py_hold(PyObject *value) {
  W ref = gc_foreign((uintptr_t)transfer(checked(value)));
  py_release();
  return ref;
}

static PyObject *py_get(W ref) {
  PyObject *value = (PyObject *)gc_foreign_value(ref);
  require(value != NULL, "invalid Python handle");
  return value;
}

static W py_callable(PyObject *value) {
  if (!PyCallable_Check(value)) {
    PyErr_SetString(PyExc_TypeError, "expected a callable Python object");
    py_error();
  }
  return py_hold(Py_NewRef(value));
}

// Check the class before invoking its instance protocol. A tuple of
// types is a valid isinstance argument but is not a class declaration.
static PyObject *py_class(const char *path) {
  PyObject *cls = PyDict_GetItemString(imports, path);
  if (!cls || !PyType_Check(cls)) {
    PyErr_Format(PyExc_TypeError, "expected a Python class at %s", path);
    py_error();
  }
  return cls;
}

static bool py_is_instance(PyObject *value, const char *path) {
  int ok = PyObject_IsInstance(value, py_class(path));
  if (ok < 0) py_error();
  return ok != 0;
}

static bool py_is_subclass(const char *child, const char *parent) {
  int ok = PyObject_IsSubclass(py_class(child), py_class(parent));
  if (ok < 0) py_error();
  return ok != 0;
}

static W py_require_overload(W choice, const char *name) {
  if (choice == (W)-1 || choice == (W)-2) {
    const char *why = choice == (W)-1 ? "no matching overload of" : "ambiguous call to";
    PyErr_Format(PyExc_TypeError, "%s `%s`", why, name);
    py_error();
  }
  return choice;
}

static W py_instance(PyObject *value, const char *path, const char *message) {
  if (!py_is_instance(value, path)) {
    PyErr_SetString(PyExc_TypeError, message);
    py_error();
  }
  return py_hold(Py_NewRef(value));
}

static W py_exception(PyObject *value, PyObject *cls, const char *message) {
  if (!PyObject_TypeCheck(value, (PyTypeObject *)cls)) {
    PyErr_SetString(PyExc_TypeError, message);
    py_error();
  }
  return py_hold(Py_NewRef(value));
}

// Building the union can collect. Keep a converted reference live
// until its containing pair is allocated.
static W py_tagged(W tag, W payload) {
  W *pair = gc_enter(2);
  pair[0] = tag;
  pair[1] = payload;
  W result = pack(pair, 2);
  gc_leave();
  return result;
}

static W py_imported(const char *path) {
  PyObject *value = PyDict_GetItemString(imports, path);
  require(value != NULL, "missing Python binding");
  return py_hold(Py_NewRef(value));
}

static W py_contains(W ref, PyObject *key) {
  int result = PySequence_Contains(py_get(ref), key);
  drop(key);
  if (result < 0) py_error();
  return (W)result;
}

static W py_item(W ref, PyObject *key) {
  PyObject *item = PyObject_GetItem(py_get(ref), key);
  drop(key);
  return py_hold(item);
}

// Root a new reference before releasing any collected objects. A
// destructor may reenter Goo, including another call to this binding.
static void unpack_item(W *slot, PyObject *item) {
  *slot = gc_foreign((uintptr_t)item);
  py_release();
}

static W py_unpack(W ref, W before, W rest, W after) {
  PyObject *iterator = checked(PyObject_GetIter(py_get(ref)));
  W width = before + rest + after;
  W *items = gc_enter(width);
  for (W i = 0; i < before; i++) {
    PyObject *item = PyIter_Next(iterator);
    if (!item) {
      if (!PyErr_Occurred()) {
        PyErr_Format(PyExc_ValueError,
          "not enough values to unpack (expected %s%u, got %u)",
          rest ? "at least " : "", before + after, i);
      }
      py_error();
    }
    unpack_item(&items[i], item);
  }
  if (rest) {
    // Like UNPACK_EX, collect from the current iterator. This preserves
    // Python's iteration and length-hint hooks, including their errors.
    PyObject *middle = checked(PySequence_List(iterator));
    Py_ssize_t count = PyList_GET_SIZE(middle);
    if (count < after) {
      PyErr_Format(PyExc_ValueError,
        "not enough values to unpack (expected at least %u, got %u)",
        before + after, before + (W)count);
      py_error();
    }
    for (W i = 0; i < after; i++) {
      PyObject *item = PyList_GET_ITEM(middle, count - after + i);
      unpack_item(&items[before + 1 + i], Py_NewRef(item));
    }
    if (after && PyList_SetSlice(middle, count - after, count, NULL) < 0) py_error();
    unpack_item(&items[before], transfer(middle));
  } else {
    // Probe only once for excess items in a fixed-width binding.
    PyObject *extra = PyIter_Next(iterator);
    if (extra) {
      Py_DECREF(extra);
      PyErr_Format(PyExc_ValueError, "too many values to unpack (expected %u)", width);
      py_error();
    }
    if (PyErr_Occurred()) py_error();
  }
  drop(iterator);
  W tuple = pack(items, width);
  gc_leave();
  return tuple;
}

static W py_next(W cursor) {
  PyObject *item = PyIter_Next(py_get(cursor));
  if (item) return py_hold(item);
  if (PyErr_Occurred()) py_error();
  // All live Python handles are nonzero, including a handle for Py_None.
  return 0;
}

typedef PyObject *(*ToPython)(W);
typedef struct {
  W value;
  ToPython convert;
  const char *keyword;
} GooArg;

static PyObject *py_power(PyObject *base, PyObject *exponent) {
  return PyNumber_Power(base, exponent, Py_None);
}

// RichCompareBool can short-circuit identical operands and coerces
// custom results. Retain the object returned by RichCompare instead.
static W py_compare(int relation, GooArg lhs, GooArg rhs) {
  PyObject *left = lhs.convert(lhs.value);
  PyObject *right = rhs.convert(rhs.value);
  PyObject *result = PyObject_RichCompare(left, right, relation);
  drop(right);
  drop(left);
  return py_hold(result);
}

static W py_binary(binaryfunc operation, GooArg lhs, GooArg rhs) {
  PyObject *left = lhs.convert(lhs.value);
  PyObject *right = rhs.convert(rhs.value);
  PyObject *result = operation(left, right);
  drop(right);
  drop(left);
  return py_hold(result);
}

static W py_slice(GooArg start, GooArg stop) {
  PyObject *first = start.convert(start.value);
  PyObject *end = stop.convert(stop.value);
  PyObject *slice = PySlice_New(first, end, NULL);
  drop(end);
  drop(first);
  return py_hold(slice);
}

static W py_set_attr(W ref, const char *name, PyObject *value) {
  int status = PyObject_SetAttrString(py_get(ref), name, value);
  drop(value);
  if (status < 0) py_error();
  return 0;
}

static W py_set_item(W ref, GooArg index, GooArg assigned) {
  // Sequence conversions explicitly. A failing value conversion can
  // unwind after the key has acquired a temporary Python reference.
  PyObject *key = index.convert(index.value);
  PyObject *value = assigned.convert(assigned.value);
  int status = PyObject_SetItem(py_get(ref), key, value);
  drop(value);
  drop(key);
  if (status < 0) py_error();
  return 0;
}

// Dynamic arguments are accumulated as each expression is evaluated.
// Only these private containers are mutated.
static W py_push_arg(W list, GooArg arg, W expand) {
  PyObject *value = arg.convert(arg.value);
  if (expand) {
    drop(checked(PyObject_CallMethod(py_get(list), "extend", "(O)", value)));
  } else if (PyList_Append(py_get(list), value) < 0) {
    py_error();
  }
  drop(value);
  return 0;
}

// CPython's DICT_MERGE interprets these exceptions as keyword errors
// even when a custom mapping raised them from keys() or __getitem__.
_Noreturn static void py_keyword_error(void) {
  if (PyErr_ExceptionMatches(PyExc_AttributeError)) {
    PyErr_SetString(PyExc_TypeError, "argument after ** must be a mapping");
  } else if (PyErr_ExceptionMatches(PyExc_KeyError)) {
    PyObject *error = PyErr_GetRaisedException();
    PyObject *args = PyException_GetArgs(error);
    if (PyTuple_GET_SIZE(args) == 1) {
      PyErr_Format(PyExc_TypeError, "multiple values for keyword argument '%S'",
        PyTuple_GET_ITEM(args, 0));
      Py_DECREF(error);
    } else {
      PyErr_SetRaisedException(error);
    }
    Py_DECREF(args);
  }
  py_error();
}

static void py_require_new_key(PyObject *dict, PyObject *key) {
  int present = PyDict_Contains(dict, key);
  if (present < 0) py_keyword_error();
  if (present) {
    PyErr_Format(PyExc_TypeError, "multiple values for keyword argument '%S'", key);
    py_error();
  }
}

static void py_merge_mapping(PyObject *dest, PyObject *value) {
  if (PyDict_Check(value) && Py_TYPE(value)->tp_iter == PyDict_Type.tp_iter) {
    // CPython expands a dict using its stored entries unless the
    // subclass replaces iteration. Merge without overwriting earlier
    // labels. Every input must have added exactly one new entry.
    Py_ssize_t before = PyDict_Size(dest);
    Py_ssize_t count = PyDict_Size(value);
    if (PyDict_Merge(dest, value, 0) < 0) py_keyword_error();
    if (PyDict_Size(dest) - before != count) {
      PyErr_SetString(PyExc_TypeError, "multiple values for a keyword argument");
      py_error();
    }
  } else {
    PyObject *keys = PyMapping_Keys(value);
    if (!keys) py_keyword_error();
    checked(keys);
    for (Py_ssize_t i = 0; i < PyList_GET_SIZE(keys); i++) {
      // A mapping may return its own list and mutate it during lookup.
      PyObject *key = checked(Py_NewRef(PyList_GET_ITEM(keys, i)));
      py_require_new_key(dest, key);
      PyObject *item = PyObject_GetItem(value, key);
      if (!item) py_keyword_error();
      checked(item);
      if (PyDict_SetItem(dest, key, item) < 0) py_keyword_error();
      drop(item);
      drop(key);
    }
    drop(keys);
  }
}

static W py_merge_keywords(W dict, const char *label, GooArg arg) {
  PyObject *dest = py_get(dict);
  PyObject *value = arg.convert(arg.value);
  if (label) {
    PyObject *key = checked(PyUnicode_FromString(label));
    py_require_new_key(dest, key);
    if (PyDict_SetItem(dest, key, value) < 0) py_keyword_error();
    drop(key);
  } else {
    py_merge_mapping(dest, value);
  }
  drop(value);
  return 0;
}

// Consume a checked reference, including a fresh conversion from Goo.
static W py_call_keywords(PyObject *function, PyObject *keywords) {
  PyObject *result = PyObject_VectorcallDict(function, NULL, 0, keywords);
  drop(keywords);
  return py_hold(result);
}

static bool py_plain_keywords(PyObject *mapping) {
  if (!PyDict_CheckExact(mapping)) return false;
  // Merging a sparse dictionary can recompare colliding keys. Even a
  // str subclass can run Python code or raise an exception at that point.
  Py_ssize_t position = 0;
  PyObject *key;
  while (PyDict_Next(mapping, &position, &key, NULL)) {
    if (!PyUnicode_CheckExact(key)) return false;
  }
  return true;
}

static W py_call_mapping(W ref, W *source, bool clear) {
  PyObject *function = py_get(ref);
  PyObject *mapping = py_get(*source);
  // Vectorcall supplies separate names and values. A tp_call fallback
  // can see the dictionary itself, so it needs an isolated snapshot.
  if (PyVectorcall_Function(function) && py_plain_keywords(mapping)) {
    PyObject *result = PyObject_VectorcallDict(function, NULL, 0, mapping);
    if (clear) py_clear(source);
    return py_hold(result);
  }
  PyObject *keywords = checked(PyDict_New());
  py_merge_mapping(keywords, mapping);
  if (clear) py_clear(source);
  return py_call_keywords(function, keywords);
}

static W py_expanded_call(W ref, W list, W dict) {
  PyObject *values = checked(PyList_AsTuple(py_get(list)));
  PyObject *result = PyObject_Call(py_get(ref), values, py_get(dict));
  drop(values);
  return py_hold(result);
}

static W py_call(W ref, W positional, W count, const GooArg *args) {
  PyObject *values = checked(PyTuple_New(positional));
  PyObject *keywords = count > positional ? checked(PyDict_New()) : NULL;
  for (W i = 0; i < count; i++) {
    PyObject *value = args[i].convert(args[i].value);
    if (i < positional) {
      PyTuple_SET_ITEM(values, i, transfer(value));
    } else {
      int status = PyDict_SetItemString(keywords, args[i].keyword, value);
      drop(value);
      if (status < 0) py_error();
    }
  }
  PyObject *result = PyObject_Call(py_get(ref), values, keywords);
  if (keywords) drop(keywords);
  drop(values);
  return py_hold(result);
}

static PyObject *py_complex(W value) {
  double parts[2];
  memcpy(parts, data(value), sizeof parts);
  return checked(PyComplex_FromDoubles(parts[0], parts[1]));
}

static PyObject *py_range(W value) {
  W *p = data(value);
  return checked(PyObject_CallFunction((PyObject *)&PyRange_Type, "iii",
    (int32_t)p[1], (int32_t)p[2], (int32_t)p[3]));
}

static PyObject *py_text(W value) {
  W *p = data(value);
  return checked(PyUnicode_DecodeUTF8((char *)(p + 1), p[0], "strict"));
}

static PyObject *py_octets(const char *src, W count, bool readonly) {
  if (readonly) return checked(PyBytes_FromStringAndSize(src, count));
  return checked(PyByteArray_FromStringAndSize(src, count));
}

static PyObject *py_buffer(W value, bool readonly) {
  W *p = data(value);
  return py_octets((char *)(p + 1), p[0], readonly);
}

static PyObject *py_view(W value) {
  W *p = data(value), *owner = data(p[1]);
  require(p[2] <= owner[0] && p[0] <= owner[0] - p[2], "invalid view");
  PyObject *copy = py_octets((char *)(owner + 1) + p[2], p[0], p[3]);
  PyObject *view = PyMemoryView_FromObject(copy);
  drop(copy);
  return checked(view);
}

// Use public signed little-endian conversions on all three supported
// versions. Decimal string conversions have a configurable digit limit.
static PyObject *py_signed(PyObject *object, const char *method, PyObject *arg) {
  PyObject *fn = checked(PyObject_GetAttrString(object, method));
  PyObject *args = checked(Py_BuildValue("(Os)", arg, "little"));
  PyObject *kwargs = checked(Py_BuildValue("{s:O}", "signed", Py_True));
  PyObject *result = PyObject_Call(fn, args, kwargs);
  drop(kwargs);
  drop(args);
  drop(fn);
  return checked(result);
}

static PyObject *py_integer(W value) {
  PyObject *bytes = py_buffer(value, true);
  PyObject *integer = py_signed((PyObject *)&PyLong_Type, "from_bytes", bytes);
  drop(bytes);
  return integer;
}

static PyObject *py_list(W value, ToPython convert) {
  W *p = data(value);
  PyObject *list = checked(PyList_New(p[0]));
  for (W i = 0; i < p[0]; i++) {
    PyList_SET_ITEM(list, i, transfer(convert(p[1 + i])));
  }
  return list;
}

static PyObject *fill_dict(PyObject *dict, W value, ToPython key, ToPython val) {
  W *p = data(value);
  for (W i = 0; i < p[0]; i++) {
    W *pair = data(p[1 + i]);
    PyObject *k = key(pair[0]);
    PyObject *v = val(pair[1]);
    int status = PyDict_SetItem(dict, k, v);
    drop(k);
    drop(v);
    if (status < 0) py_error();
  }
  return dict;
}

static PyObject *py_dict(W value, ToPython key, ToPython val) {
  return fill_dict(checked(PyDict_New()), value, key, val);
}

static PyObject *py_set(W value, ToPython convert, bool frozen) {
  PyObject *list = py_list(value, convert);
  PyObject *set = frozen ? PyFrozenSet_New(list) : PySet_New(list);
  drop(list);
  return checked(set);
}

static W from_py_text(PyObject *text) {
  Py_ssize_t length;
  const char *src = PyUnicode_AsUTF8AndSize(checked(text), &length);
  if (!src) py_error();
  W result = buffer(src, checked_size(length));
  drop(text);
  return result;
}

static W from_py_bytes(PyObject *value) {
  PyObject *bytes = checked(PyObject_CallOneArg((PyObject *)&PyBytes_Type, value));
  W result = buffer(PyBytes_AS_STRING(bytes), checked_size(PyBytes_GET_SIZE(bytes)));
  drop(bytes);
  return result;
}

static W from_py_bool(PyObject *value) {
  int result = PyObject_IsTrue(value);
  if (result < 0) py_error();
  return (W)result;
}

static W from_py_i32(PyObject *value) {
  PyObject *number = checked(PyNumber_Long(value));
  unsigned long result = PyLong_AsUnsignedLongMask(number);
  drop(number);
  if (PyErr_Occurred()) py_error();
  return (W)result;
}

static W from_py_float(PyObject *value) {
  PyObject *number = checked(PyObject_CallOneArg((PyObject *)&PyFloat_Type, value));
  double result = PyFloat_AS_DOUBLE(number);
  drop(number);
  return box_float(result);
}

static W from_py_complex(PyObject *value) {
  PyObject *number = checked(PyObject_CallOneArg((PyObject *)&PyComplex_Type, value));
  Py_complex z = PyComplex_AsCComplex(number);
  drop(number);
  if (PyErr_Occurred()) py_error();
  return literal((double[]){z.real, z.imag}, 2 * sizeof(double));
}

static W from_py_int(PyObject *value) {
  PyObject *number = checked(PyNumber_Long(value));
  PyObject *width = checked(PyObject_CallMethod(number, "bit_length", NULL));
  Py_ssize_t bits = PyLong_AsSsize_t(width);
  drop(width);
  if (bits < 0) py_error();
  PyObject *length = checked(PyLong_FromSsize_t(bits / 8 + 1));
  PyObject *bytes = py_signed(number, "to_bytes", length);
  drop(length);
  drop(number);
  W size = checked_size(PyBytes_GET_SIZE(bytes));
  const unsigned char *p = (unsigned char *)PyBytes_AS_STRING(bytes);
  if (size > 1 && p[size - 1] == 255 && p[size - 2] >= 128) size--;
  W result = buffer(p, size);
  drop(bytes);
  return result;
}
