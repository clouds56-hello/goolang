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
  program.check_standalone(crate::syntax::FunctionTarget::Native)?;
  check_bindings(program, true)
}

pub(super) fn check_bindings(program: &Program, extension: bool) -> Result<(), String> {
  for f in program.functions.iter().filter(|f| exports(f, extension)) {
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

fn exports(f: &Function, extension: bool) -> bool {
  (extension && f.public) || f.class_member().is_some()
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

// Create the class once per interpreter module. The Python descriptor
// binds self, while the underlying function retains the interpreter's
// bindings for nested calls, threads and exception handling.
fn define_classes(out: &mut String, program: &Program, extension: bool) {
  let owner = if extension { "module" } else { "imports" };
  out.push_str(
    "static void define_classes(PyObject *module) {
  if (!module) py_error();
  PyObject *module_name = checked(PyModule_GetNameObject(module));
",
  );
  for (key, class) in &program.python_classes {
    let name = escape(class.name.as_bytes());
    let base = escape(class.base.as_bytes());
    let binding = escape(crate::ir::PythonClass::binding(key).as_bytes());
    writeln!(
      out,
      "  {{
    PyObject *name = checked(PyUnicode_FromString({name}));
    PyObject *bases = checked(PyTuple_Pack(1, py_class({base})));
    PyObject *ns = checked(PyDict_New());
    if (PyDict_SetItemString(ns, \"__module__\", module_name) < 0) py_error();"
    )
    .unwrap();
    for method in class.methods.values() {
      let id = method.function;
      let descriptor = if method.is_static {
        "PyStaticMethod_New"
      } else {
        "PyInstanceMethod_New"
      };
      writeln!(
        out,
        "    {{
      PyObject *func = checked(PyCFunction_NewEx(&method_{id}, {owner}, module_name));"
      )
      .unwrap();
      for decorator in method.decorators.iter().rev() {
        let path = escape(decorator.as_bytes());
        writeln!(
          out,
          "      {{
        PyObject *decorator = PyDict_GetItemString(imports, {path});
        require(decorator != NULL, \"missing Python decorator\");
        PyObject *wrapped = checked(PyObject_CallOneArg(decorator, func));
        drop(func);
        func = wrapped;
      }}"
        )
        .unwrap();
      }
      writeln!(
        out,
        "      PyObject *method = checked({descriptor}(func));
      if (PyDict_SetItemString(ns, method_{id}.ml_name, method) < 0) py_error();
      drop(method);
      drop(func);
    }}"
      )
      .unwrap();
    }
    writeln!(
      out,
      "    PyObject *cls = checked(PyObject_CallFunctionObjArgs(
      (PyObject *)&PyType_Type, name, bases, ns, NULL));
    if (PyDict_SetItemString(imports, {binding}, cls) < 0) py_error();"
    )
    .unwrap();
    if class.public {
      writeln!(
        out,
        "    if (PyModule_AddObjectRef(module, {name}, cls) < 0) py_error();"
      )
      .unwrap();
    }
    out.push_str(
      "    drop(cls);
    drop(ns);
    drop(bases);
    drop(name);
  }
",
    );
  }
  out.push_str("  drop(module_name);\n}\n");
}

pub(super) fn generate(
  out: &mut String,
  conversions: &mut python::Conversions,
  program: &Program,
  module: Option<&str>,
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
    .filter(|(_, f)| exports(f, module.is_some()))
  {
    let member = f.class_member().map(|(_, name)| name);
    let name = member.unwrap_or(&f.name);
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
    if f.kernel {
      writeln!(
        out,
        "static PyObject *out_{id}(PyObject *module, PyObject *pair) {{
  return tensor_call(PyTuple_GET_ITEM(pair, 0), kernels_{id}, PyTuple_GET_ITEM(pair, 1));
}}"
      )
      .unwrap();
    }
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
        name,
        "guard",
        "module",
        &format!("call_{id}"),
        None,
      );
    }
    writeln!(out, "  return guard(module, args, call_{id});\n}}").unwrap();
    let doc = if f.kernel {
      None
    } else {
      params.text_signature(name)
    }
    .map_or_else(|| "NULL".to_owned(), |s| escape(s.as_bytes()));
    let definition = format!(
      "{{ {}, (PyCFunction)(void (*)(void))wrap_{id}, METH_VARARGS | METH_KEYWORDS, {doc} }}",
      escape(name.as_bytes())
    );
    if member.is_some() {
      writeln!(out, "static PyMethodDef method_{id} = {definition};").unwrap();
    } else {
      writeln!(methods, "  {definition},").unwrap();
    }
  }
  if !program.python_classes.is_empty() {
    define_classes(out, program, module.is_some());
  }
  let Some(module) = module else { return };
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
  if !program.python_classes.is_empty() {
    out.push_str("  define_classes(module);\n");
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
