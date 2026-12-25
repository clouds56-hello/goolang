//! CPython modules share the native implementation of every Goo function.
//! Only the public call boundary converts values and translates failures.
use super::*;
use crate::ir::{PythonDefaults, callables};
use ops::{constant, escape};
use std::collections::BTreeMap;

fn supported_input(ty: &Ty) -> bool {
  match ty {
    Ty::List(_) | Ty::Tuple(_) => ty.parts().all(supported_input),
    Ty::Union(_) => ty.checked_python_value(),
    Ty::Dict(key, value) => **key == Ty::Str && supported_input(value),
    Ty::Set(..) | Ty::Range | Ty::MemoryView => false,
    Ty::ByteArray => true,
    ty if ty.python_reference() => true,
    _ => ty.scalar().is_some(),
  }
}

pub fn check_extension(program: &Program) -> Result<(), String> {
  check_host()?;
  for f in program.functions.iter().filter(|f| f.public) {
    for (i, ty) in f.params.iter().enumerate() {
      let callable = matches!(callables::payload(ty), Ty::Function(params, result)
        if !f.kernel && callables::validate(params, result, f.span).is_ok());
      if !callable && !supported_input(ty) {
        return Err(format!(
          "cannot expose parameter {} of `{}` with type {ty} through a native Python extension. Use a supported value or a PyObject wrapper.",
          i + 1,
          f.name
        ));
      }
    }
    let (output, _) = f.python_result();
    if !output.python_output() {
      return Err(format!(
        "cannot return {} from `{}` through a native Python extension. Use a supported value or a PyObject wrapper.",
        output, f.name
      ));
    }
  }
  Ok(())
}

struct Inputs {
  converters: BTreeMap<Ty, usize>,
  dictionaries: BTreeMap<Ty, usize>,
  callables: callables::Inputs,
}

impl Inputs {
  fn converter(&mut self, out: &mut String, ty: &Ty) -> String {
    if let Some(id) = self.converters.get(ty) {
      return format!("input_{id}");
    }
    let snapshot = match ty {
      Ty::Union(members) => {
        if let Some((function, tag)) = callables::optional(ty) {
          let convert = self.converter(out, function);
          format!(
            "  if (arg == Py_None) return py_tagged({}, 0);\n  return py_tagged({tag}, {convert}(arg));\n",
            1 - tag
          )
        } else {
          python::union_input(
            members,
            &escape(format!("expected {ty}").as_bytes()),
            |member| {
              let value = format!("{}(arg)", self.converter(out, member));
              (self.dictionaries.get(member).copied(), value)
            },
          )
        }
      }
      Ty::List(_) | Ty::Tuple(_) | Ty::Dict(..) => {
        python::snapshot(ty, self.dictionaries.contains_key(ty), |item, value| {
          format!("{}({value})", self.converter(out, item))
        })
      }
      _ => String::new(),
    };
    let id = self.converters.len();
    self.converters.insert(ty.clone(), id);
    let name = format!("input_{id}");
    writeln!(out, "static W {name}(PyObject *arg) {{").unwrap();
    if let Some(adapter) = self.callables.get(ty) {
      writeln!(out, "  return input_callable({adapter}, arg);\n}}").unwrap();
      return name;
    }
    if let Some(check) = python::instance("arg", ty, &format!("expected {ty}")) {
      writeln!(out, "  return {check};\n}}").unwrap();
      return name;
    }
    if let Some(id) = self.dictionaries.get(ty) {
      writeln!(out, "  if (Py_IS_TYPE(arg, (PyTypeObject *)dictionary_class({id}))) return shared_hold(Py_NewRef(arg), {id});").unwrap();
    }
    let check = match ty {
      Ty::Union(_) | Ty::PyObject => None,
      Ty::Float => Some("PyFloat_CheckExact(arg) || PyLong_CheckExact(arg)".to_owned()),
      _ => Some(python::exact_input(ty, "arg")),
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
      Ty::List(_) | Ty::Dict(..) | Ty::Union(_) => out.push_str(&snapshot),
      Ty::Tuple(fields) => {
        writeln!(out, "  arity(arg, {});", fields.len()).unwrap();
        out.push_str(&snapshot);
      }
      _ => {
        let result = match ty {
          Ty::PyObject => "py_hold(Py_NewRef(arg))",
          Ty::NoneType => "0",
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
  callables: callables::Inputs,
) {
  let mut inputs = Inputs {
    converters: BTreeMap::new(),
    dictionaries: conversions.dictionaries.clone(),
    callables,
  };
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
    let (output, _) = f.python_result();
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
    let extra = match &f.python_defaults {
      PythonDefaults::Bound { count, .. } => *count,
      _ => 0,
    };
    writeln!(out, "  W *values = gc_enter({});", args.len() + extra).unwrap();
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
    if let PythonDefaults::Initializers(defaults) = &f.python_defaults {
      for (offset, default) in defaults.iter().enumerate() {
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
    }
    let target = if let PythonDefaults::Bound { entry, .. } = &f.python_defaults {
      for offset in 0..extra {
        writeln!(
          out,
          "  values[{}] = PyTuple_GET_ITEM(args, {}) != Py_Ellipsis;",
          args.len() + offset,
          params.required + offset
        )
        .unwrap();
      }
      *entry
    } else {
      id
    };
    conversions.return_value(out, &result, &format!("f{target}(0, values)"), f);
    out.push_str("}\n");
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
        python::keyword_dispatch(
          out,
          &params,
          &f.name,
          "guard",
          "module",
          &format!("call_{id}"),
          None,
        );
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
  out.push_str("static PyObject *initialize(PyObject *module, PyObject *args) {\n");
  // An import can reenter the module and copy its exports onto a class.
  for f in program
    .functions
    .iter()
    .filter(|f| f.public && f.python_method)
  {
    writeln!(out, "  bind_method(module, {});", escape(f.name.as_bytes())).unwrap();
  }
  out.push_str("  py_imports();\n");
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
