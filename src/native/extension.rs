//! CPython modules share the native implementation of every Goo function.
//! Only the public call boundary converts values and translates failures.
use super::*;
use ops::{constant, escape};
use std::collections::BTreeMap;

fn supported(ty: &Ty, output: bool) -> bool {
  match ty {
    Ty::List(_) | Ty::Tuple(_) => ty.parts().all(|t| supported(t, output)),
    Ty::Dict(..) | Ty::Set(..) | Ty::Range | Ty::MemoryView => {
      output && ty.parts().all(|t| supported(t, true))
    }
    Ty::PyObject | Ty::ByteArray | Ty::Unit => true,
    _ => ty.scalar().is_some(),
  }
}

pub fn check_extension(program: &Program) -> Result<(), String> {
  check_host()?;
  for f in program.functions.iter().filter(|f| f.public) {
    for (i, ty) in f.params.iter().enumerate() {
      if !supported(ty, false) {
        return Err(format!(
          "cannot expose parameter {} of `{}` with type {ty} through a native Python extension. Use a supported value or a PyObject wrapper.",
          i + 1,
          f.name
        ));
      }
    }
    let (output, _) = f.python_result();
    if !supported(output, true) {
      return Err(format!(
        "cannot return {} from `{}` through a native Python extension. Use a supported value or a PyObject wrapper.",
        output, f.name
      ));
    }
  }
  Ok(())
}

#[derive(Default)]
struct Inputs {
  converters: BTreeMap<Ty, usize>,
}

impl Inputs {
  fn converter(&mut self, out: &mut String, ty: &Ty) -> String {
    if let Some(id) = self.converters.get(ty) {
      return format!("input_{id}");
    }
    let children = ty
      .parts()
      .map(|t| self.converter(out, t))
      .collect::<Vec<_>>();
    let id = self.converters.len();
    self.converters.insert(ty.clone(), id);
    let name = format!("input_{id}");
    writeln!(out, "static W {name}(PyObject *arg) {{").unwrap();
    let check = match ty {
      Ty::PyObject => None,
      Ty::Unit | Ty::NoneType => Some("arg == Py_None"),
      Ty::I32 | Ty::Int => Some("PyLong_CheckExact(arg)"),
      Ty::Bool => Some("PyBool_Check(arg)"),
      Ty::Float => Some("PyFloat_CheckExact(arg) || PyLong_CheckExact(arg)"),
      Ty::Complex => Some("PyComplex_CheckExact(arg)"),
      Ty::Str => Some("PyUnicode_CheckExact(arg)"),
      Ty::Bytes => Some("PyBytes_CheckExact(arg)"),
      Ty::ByteArray => Some("PyByteArray_CheckExact(arg)"),
      Ty::List(_) => Some("PyList_CheckExact(arg)"),
      Ty::Tuple(_) => Some("PyTuple_CheckExact(arg)"),
      _ => unreachable!("validated extension input"),
    };
    if let Some(check) = check {
      writeln!(
        out,
        "  expect_type({check}, {}, arg);",
        escape(ty.to_string().as_bytes())
      )
      .unwrap();
    }
    match ty {
      Ty::List(_) => {
        // Freeze the Python sequence before allocating any Goo objects.
        // Even a Python finalizer must not invalidate an element index.
        writeln!(
          out,
          "  PyObject *items = checked(PyList_AsTuple(arg));
  W n = checked_size(PyTuple_GET_SIZE(items));
  W *root = gc_enter(1);
  root[0] = new_list(n);
  for (W i = 0; i < n; i++) push(root[0], {}(PyTuple_GET_ITEM(items, i)));
  drop(items);
  W result = root[0];
  gc_leave();
  return result;",
          children[0]
        )
        .unwrap();
      }
      Ty::Tuple(_) => {
        writeln!(
          out,
          "  arity(arg, {});\n  W *items = gc_enter({});",
          children.len(),
          children.len()
        )
        .unwrap();
        for (i, child) in children.iter().enumerate() {
          writeln!(out, "  items[{i}] = {child}(PyTuple_GET_ITEM(arg, {i}));").unwrap();
        }
        writeln!(
          out,
          "  W result = pack(items, {});\n  gc_leave();\n  return result;",
          children.len()
        )
        .unwrap();
      }
      _ => {
        let result = match ty {
          Ty::PyObject => "py_hold(Py_NewRef(arg))",
          Ty::Unit | Ty::NoneType => "0",
          Ty::I32 => "from_py_i32(arg)",
          Ty::Int => "from_py_int(arg)",
          Ty::Bool => "arg == Py_True",
          Ty::Float => "from_py_float(arg)",
          Ty::Complex => "from_py_complex(arg)",
          Ty::Str => "from_py_text(Py_NewRef(arg))",
          Ty::Bytes | Ty::ByteArray => "from_py_bytes(arg)",
          _ => unreachable!("validated scalar"),
        };
        writeln!(out, "  return {result};").unwrap();
      }
    }
    out.push_str("}\n");
    name
  }
}

pub(super) fn generate(
  out: &mut String,
  conversions: &mut python::Conversions,
  program: &Program,
  module: &str,
) {
  let mut inputs = Inputs::default();
  let mut methods = String::from("static PyMethodDef methods[] = {\n");
  for (id, f) in program
    .functions
    .iter()
    .enumerate()
    .filter(|(_, f)| f.public)
  {
    let args = f
      .params
      .iter()
      .map(|ty| inputs.converter(out, ty))
      .collect::<Vec<_>>();
    let (output, error) = f.python_result();
    let result = conversions.converter(output);
    if f.kernel {
      kernels::bindings(out, id, f);
    }
    writeln!(
      out,
      "static PyObject *call_{id}(PyObject *module, PyObject *args) {{
  arity(args, {});",
      args.len()
    )
    .unwrap();
    if f.kernel {
      kernels::dispatch(out, id, f);
    }
    let params = crate::python::Parameters::new(f);
    writeln!(out, "  W *values = gc_enter({});", args.len()).unwrap();
    for (i, converter) in args.iter().enumerate() {
      if i >= params.required {
        writeln!(out, "  if (PyTuple_GET_ITEM(args, {i}) != Py_Ellipsis)").unwrap();
        out.push_str("  ");
      }
      writeln!(
        out,
        "  values[{i}] = {converter}(PyTuple_GET_ITEM(args, {i}));"
      )
      .unwrap();
    }
    // Supplied arguments and earlier defaults stay in the same root
    // frame during allocation, exception handling and Python reentry.
    for (offset, default) in f.python_defaults.iter().enumerate() {
      let i = params.required + offset;
      let mut inputs = String::from("NULL");
      if !default.inputs.is_empty() {
        inputs = String::from("(const W[]){");
        for slot in &default.inputs {
          write!(inputs, "values[{slot}],").unwrap();
        }
        inputs.push('}');
      }
      writeln!(
        out,
        "  if (PyTuple_GET_ITEM(args, {i}) == Py_Ellipsis) {{
    values[{i}] = f{}(0, {inputs});
  }}",
        default.function
      )
      .unwrap();
    }
    if let Some(error) = error {
      writeln!(
        out,
        "  W *outcome = data(f{id}(0, values));\n  if (outcome[0]) {{"
      )
      .unwrap();
      if *error == Ty::Str {
        out.push_str("    PyErr_SetObject(PyExc_ValueError, py_text(outcome[1]));\n");
      } else {
        out.push_str(
          "    PyObject *exception = py_get(outcome[1]);
    if (PyExceptionInstance_Check(exception))
      PyErr_SetRaisedException(Py_NewRef(exception));
    else
      PyErr_SetString(PyExc_TypeError, \"expected an exception instance in Result::Err\");
",
        );
      }
      writeln!(
        out,
        "    py_error();\n  }}\n  return {result}(outcome[1]);\n}}"
      )
      .unwrap();
    } else {
      writeln!(out, "  return {result}(f{id}(0, values));\n}}").unwrap();
    }
    let named = params.names.len() > params.positional_only;
    if f.kernel {
      writeln!(
        out,
        "static PyObject *out_{id}(PyObject *module, PyObject *pair) {{
  return tensor_call(PyTuple_GET_ITEM(pair, 0), kernels_{id}, PyTuple_GET_ITEM(pair, 1));
}}"
      )
      .unwrap();
    }
    let (cast, flags) = if f.kernel || named {
      writeln!(
        out,
        "static PyObject *wrap_{id}(PyObject *module, PyObject *args, PyObject *kwargs) {{"
      )
      .unwrap();
      if f.kernel {
        writeln!(out, "  if (kwargs && PyDict_GET_SIZE(kwargs)) return kernel_out(module, args, kwargs, {}, kernels_{id}, out_{id});", args.len()).unwrap();
      } else {
        let mut labels: Vec<_> = params
          .names
          .iter()
          .enumerate()
          .skip(params.positional_only)
          .collect();
        labels.sort_unstable_by_key(|&(_, label)| label);
        writeln!(out, "  static const Keyword labels[] = {{").unwrap();
        for (slot, label) in labels {
          writeln!(out, "    {{ {}, {slot} }},", escape(label.as_bytes())).unwrap();
        }
        let omitted = if f.python_defaults.is_empty() {
          String::new()
        } else {
          format!("PyTuple_GET_SIZE(args) < {} || ", args.len())
        };
        writeln!(
          out,
          "  }};
  if ({omitted}(kwargs && PyDict_GET_SIZE(kwargs))) return keyword_call(module, args, kwargs, call_{id}, {}, {}, {}, {}, labels);",
          escape(f.name.as_bytes()), args.len(), params.positional_only, params.required,
        ).unwrap();
      }
      (
        "(PyCFunction)(void (*)(void))",
        "METH_VARARGS | METH_KEYWORDS",
      )
    } else {
      writeln!(
        out,
        "static PyObject *wrap_{id}(PyObject *module, PyObject *args) {{"
      )
      .unwrap();
      ("", "METH_VARARGS")
    };
    writeln!(out, "  return guard(module, args, call_{id});\n}}").unwrap();
    let doc = if f.kernel {
      None
    } else {
      params.text_signature(&f.name)
    }
    .map_or_else(|| "NULL".to_owned(), |s| escape(s.as_bytes()));
    writeln!(
      methods,
      "  {{ {}, {cast}wrap_{id}, {flags}, {doc} }},",
      escape(f.name.as_bytes())
    )
    .unwrap();
  }
  methods.push_str("  { NULL, NULL, 0, NULL }\n};\n");
  out.push_str(&methods);
  out
    .push_str("static PyObject *initialize(PyObject *module, PyObject *args) {\n  py_imports();\n");
  for (name, value) in &program.constants {
    let convert = conversions.converter(&value.kind().into());
    writeln!(
      out,
      "  if (PyModule_AddObjectRef(module, {}, {convert}({})) < 0) py_error();",
      escape(name.as_bytes()),
      constant(value)
    )
    .unwrap();
  }
  writeln!(
    out,
    "  return checked(Py_NewRef(Py_None));
}}
static PyModuleDef_Slot slots[] = {{
  {{ Py_mod_exec, module_exec }},
  {{ 0, NULL }}
}};
static struct PyModuleDef definition = {{
  PyModuleDef_HEAD_INIT,
  {}, NULL, sizeof(ModuleState), methods, slots,
  module_traverse, module_clear, module_free
}};
PyMODINIT_FUNC PyInit_{module}(void) {{
  if ((Py_Version >> 16) != (PY_VERSION_HEX >> 16)) {{
    PyErr_Format(PyExc_ImportError, \"this Goo extension requires CPython %d.%d\",
      PY_MAJOR_VERSION, PY_MINOR_VERSION);
    return NULL;
  }}
  return PyModuleDef_Init(&definition);
}}",
    escape(module.as_bytes())
  )
  .unwrap();
}
