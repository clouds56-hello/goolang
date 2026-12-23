// The bytecode generator supplies the same class definitions as the
// bytecode target. Keep them in the module's own import environment.
#include <marshal.h>
static void load_dictionaries(void) {
  PyObject *scope = checked(PyDict_New());
  if (PyDict_SetItemString(scope, "__builtins__", PyEval_GetBuiltins()) < 0) py_error();
  PyObject *code = checked(PyMarshal_ReadObjectFromString(dictionary_code, sizeof(dictionary_code) - 1));
  PyObject *result = checked(PyEval_EvalCode(code, scope, scope));
  drop(result);
  drop(code);
  if (PyDict_SetItemString(imports, "$dictionaries", scope) < 0) py_error();
  drop(scope);
}

typedef W (*FromDictionary)(PyObject *);
typedef struct {
  const char *name;
  ToPython key, value;
  FromDictionary read_key, read_value;
} DictionaryType;

static const DictionaryType dictionary_types[];

static PyObject *dictionary_class(W id) {
  PyObject *scope = PyDict_GetItemString(imports, "$dictionaries");
  require(scope != NULL, "missing dictionary types");
  PyObject *cls = PyDict_GetItemString(scope, dictionary_types[id].name);
  require(cls != NULL, "missing dictionary class");
  return cls;
}

// A managed foreign handle has one unused word. Its high bit cannot
// occur in a collection length. Ordinary Goo tables keep their layout.
static bool is_shared_dict(W ref) {
  return data(ref)[0] > INT32_MAX;
}

static W shared_hold(PyObject *dict, W id) {
  W ref = py_hold(dict);
  data(ref)[0] = ~id;
  return ref;
}

// An erased constructor initially holds a portable table. Bind the
// shared cell once the concrete key and value converters are known.
#define PENDING_DICT (1u << 31)
static W dictionary_payload(W ref) {
  return data(ref)[0] == PENDING_DICT ? data(ref)[1] : ref;
}

static W pending_dictionary(W table) {
  W *root = gc_enter(1);
  root[0] = table;
  W ref = pack((W[]){PENDING_DICT, table}, 2);
  gc_leave();
  return ref;
}

static W shared_collect(W entries, W id) {
  const DictionaryType *spec = &dictionary_types[id];
  PyObject *dict = checked(PyObject_CallNoArgs(dictionary_class(id)));
  fill_dict(dict, entries, spec->key, spec->value);
  return shared_hold(transfer(dict), id);
}

static PyObject *shared_export(W ref, W id) {
  W dict = dictionary_payload(ref);
  if (!is_shared_dict(dict)) {
    require(dict != ref, "missing shared dictionary cell");
    dict = shared_collect(dict, id);
    data(ref)[1] = dict;
  }
  return checked(Py_NewRef(py_get(dict)));
}

static W shared_result(PyObject *arg, W id, FromDictionary snapshot, const char *message) {
  if (Py_IS_TYPE(arg, (PyTypeObject *)dictionary_class(id))) {
    return shared_hold(Py_NewRef(arg), id);
  }
  if (PyDict_CheckExact(arg)) return pending_dictionary(snapshot(arg));
  PyErr_SetString(PyExc_TypeError, message);
  py_error();
}

static W shared_length(W ref) {
  ref = dictionary_payload(ref);
  W length = data(ref)[0];
  return length > INT32_MAX ? checked_size(PyDict_Size(py_get(ref))) : length;
}

static W shared_lookup(W code, W ref, W key, bool membership) {
  ref = dictionary_payload(ref);
  if (!is_shared_dict(ref)) return eval(code, ref, key, 0, INT32_MAX);
  const DictionaryType *spec = &dictionary_types[~data(ref)[0]];
  PyObject *index = spec->key(key);
  if (membership) return py_contains(ref, index);
  // The native reader below checks the result. Fetch it directly
  // to avoid running an identical bytecode check first.
  PyObject *item = PyDict_GetItemWithError(py_get(ref), index);
  if (!item) {
    if (!PyErr_Occurred()) PyErr_SetObject(PyExc_KeyError, index);
    drop(index);
    py_error();
  }
  PyObject *value = checked(Py_NewRef(item));
  drop(index);
  W result = spec->read_value(value);
  drop(value);
  return result;
}

// A Goo entry traversal takes a snapshot before running user code.
// Check both fields, including after a direct base-dict write.
static W shared_entries(W ref) {
  ref = dictionary_payload(ref);
  if (!is_shared_dict(ref)) return ref;
  const DictionaryType *spec = &dictionary_types[~data(ref)[0]];
  PyObject *entries = checked(PyDict_Items(py_get(ref)));
  W count = checked_size(PyList_GET_SIZE(entries));
  W *roots = gc_enter(3);
  roots[0] = new_list(count);
  for (W i = 0; i < count; i++) {
    PyObject *pair = PyList_GET_ITEM(entries, i);
    roots[1] = spec->read_key(PyTuple_GET_ITEM(pair, 0));
    roots[2] = spec->read_value(PyTuple_GET_ITEM(pair, 1));
    push(roots[0], pack(roots + 1, 2));
  }
  drop(entries);
  W result = roots[0];
  gc_leave();
  return result;
}

static W shared_translate(W code, W text, W dictionary) {
  W *root = gc_enter(1);
  root[0] = shared_entries(dictionary);
  W result = eval(code, text, root[0], 0, INT32_MAX);
  gc_leave();
  return result;
}

static PyObject *snapshot_dictionary(W ref, ToPython key, ToPython value) {
  W *root = gc_enter(1);
  root[0] = shared_entries(ref);
  PyObject *result = py_dict(root[0], key, value);
  gc_leave();
  return result;
}
