//! Generate CPython C API calls only for programs that require a Python host.
//! Each checked argument type has one converter, shared across call sites.
use super::*;
use crate::{
  ir::{PythonArg, PythonOp},
  syntax::{Binary, Unary},
};
use goo_runtime::{Access, Collection, Kind, Sequence, Table};
use ops::escape;
use std::collections::{BTreeMap, BTreeSet};

mod dictionaries;

pub(super) fn configure(command: &mut Command, extension: bool) -> Result<(), String> {
  let config = env::var_os("GOO_PYTHON_CONFIG")
    .or_else(|| {
      let mut path = env::var_os("GOO_PYTHON")?;
      path.push("-config");
      let file = std::path::Path::new(&path);
      (file.is_absolute() && file.is_file()).then_some(path)
    })
    .unwrap_or_else(|| "python3-config".into());
  let mut options = Command::new(&config);
  options.arg("--includes");
  if !extension {
    options.args(["--embed", "--ldflags"]);
  }
  let result = options
    .output()
    .map_err(|e| format!("cannot launch {config:?} for native Python hosting: {e}. Install CPython development files or set GOO_PYTHON_CONFIG."))?;
  if !result.status.success() {
    return Err(format!(
      "{config:?} failed to configure CPython embedding ({}): {}",
      result.status,
      String::from_utf8_lossy(&result.stderr)
    ));
  }
  command.arg("-DGOO_WITH_PYTHON");
  let flags = std::str::from_utf8(&result.stdout)
    .map_err(|_| format!("{config:?} produced a non-UTF-8 flag"))?;
  for flag in flags.split_ascii_whitespace() {
    command.arg(flag);
    if let Some(dir) = flag.strip_prefix("-L")
      && std::path::Path::new(dir).is_absolute()
    {
      command.args(["-Xlinker", "-rpath", "-Xlinker", dir]);
    }
  }
  Ok(())
}

pub(super) fn instance(value: &str, ty: &Ty, message: &str) -> Option<String> {
  let message = escape(message.as_bytes());
  if let Ty::Exception(kind) = ty {
    return Some(format!(
      "py_exception({value}, PyExc_{}, {message})",
      kind.name()
    ));
  }
  let path = escape(ty.python_class()?.as_bytes());
  Some(format!("py_instance({value}, {path}, {message})"))
}

pub(super) fn exact_input(ty: &Ty, arg: &str) -> String {
  match ty {
    Ty::NoneType => format!("{arg} == Py_None"),
    Ty::PyObject => format!("{arg} != Py_None"),
    Ty::I32 | Ty::Int => format!("PyLong_CheckExact({arg})"),
    Ty::Bool => format!("PyBool_Check({arg})"),
    Ty::Float => format!("PyFloat_CheckExact({arg})"),
    Ty::Complex => format!("PyComplex_CheckExact({arg})"),
    Ty::Str => format!("PyUnicode_CheckExact({arg})"),
    Ty::Bytes => format!("PyBytes_CheckExact({arg})"),
    Ty::ByteArray => format!("PyByteArray_CheckExact({arg})"),
    Ty::List(_) => format!("PyList_CheckExact({arg})"),
    Ty::Dict(..) => format!("PyDict_CheckExact({arg})"),
    Ty::Tuple(_) => format!("PyTuple_CheckExact({arg})"),
    _ => unreachable!("expected a Python built-in kind"),
  }
}

// The same discriminator serves public arguments and checked results.
// The payload conversion retains each boundary's own range rules.
pub(super) fn union_input(
  members: &[Ty],
  message: &str,
  mut convert: impl FnMut(&Ty) -> (Option<usize>, String),
) -> String {
  let tagged = |path: &[usize], mut value: String| {
    for tag in path.iter().rev() {
      value = format!("py_tagged({tag}, {value})");
    }
    value
  };
  let mut body = String::new();
  let mut classes = String::new();
  let choices = Ty::python_choices(members);
  for (tag, (tags, ty)) in choices.iter().enumerate() {
    let check = match ty {
      Ty::Exception(kind) => Some(format!(
        "PyObject_TypeCheck(arg, (PyTypeObject *)PyExc_{})",
        kind.name()
      )),
      _ => ty
        .python_class()
        .map(|path| format!("py_is_instance(arg, {})", escape(path.as_bytes()))),
    };
    if let Some(check) = check {
      writeln!(
        classes,
        "  if ({check}) {{
    if (match >= 0) {{
      PyErr_SetString(PyExc_TypeError, \"ambiguous Python union member\");
      py_error();
    }}
    match = {tag};
  }}"
      )
      .unwrap();
    } else {
      let (dictionary, value) = convert(ty);
      let mut kind = exact_input(ty, "arg");
      if let Some(id) = dictionary {
        write!(
          kind,
          " || Py_IS_TYPE(arg, (PyTypeObject *)dictionary_class({id}))"
        )
        .unwrap();
      }
      writeln!(body, "  if ({kind}) return {};", tagged(tags, value)).unwrap();
    }
  }
  if !classes.is_empty() {
    body.push_str("  int match = -1;\n");
    body.push_str(&classes);
    if choices.len() == members.len() {
      body.push_str("  if (match >= 0) return py_tagged((W)match, py_hold(Py_NewRef(arg)));\n");
    } else {
      for (index, (path, ty)) in choices.iter().enumerate() {
        if ty.python_reference() {
          writeln!(
            body,
            "  if (match == {index}) return {};",
            tagged(path, "py_hold(Py_NewRef(arg))".into())
          )
          .unwrap();
        }
      }
    }
  }
  writeln!(
    body,
    "  PyErr_SetString(PyExc_TypeError, {message});\n  py_error();"
  )
  .unwrap();
  body
}

pub(super) fn imports(
  out: &mut String,
  program: &Program,
  conversions: &mut Conversions,
  dictionaries: &BTreeSet<Ty>,
) -> Result<(), String> {
  out.push_str(include_str!("python.c"));
  conversions.prepare_dictionaries(out, dictionaries)?;
  out.push_str("static void py_imports(void) {\n");
  for path in program.python_imports.iter().flatten() {
    let full = escape(path.as_bytes());
    if path == crate::tilelang::CACHE {
      writeln!(
        out,
        "  PyObject *cache = checked(PyDict_New());
  if (PyDict_SetItemString(imports, {full}, cache) < 0) py_error();
  drop(cache);"
      )
      .unwrap();
    } else if let Some((module, member)) = path.rsplit_once('.') {
      writeln!(
        out,
        "  py_bind({full}, {}, {});",
        escape(module.as_bytes()),
        escape(member.as_bytes())
      )
      .unwrap();
    } else {
      writeln!(out, "  py_bind({full}, {full}, NULL);").unwrap();
    }
  }
  let plans = crate::tilelang::runtime_plans(program);
  if !plans.is_empty() {
    out.push_str("  PyObject *json = checked(PyImport_ImportModule(\"json\"));\n");
    for (binding, data) in plans {
      writeln!(
        out,
        "  {{
    PyObject *plan = checked(PyObject_CallMethod(json, \"loads\", \"y\", {}));
    if (PyDict_SetItemString(imports, {}, plan) < 0) py_error();
    drop(plan);
  }}",
        escape(&data),
        escape(binding.as_bytes())
      )
      .unwrap();
    }
    out.push_str("  drop(json);\n");
  }
  if !conversions.dictionaries.is_empty() {
    out.push_str("  load_dictionaries();\n");
  }
  out.push_str("}\n");
  Ok(())
}

// Both extension arguments and typed results take independent snapshots.
// Freeze the entries before a conversion can trigger a Python finalizer.
// Each nested object stays rooted through subsequent Goo allocations.
pub(super) fn snapshot(
  ty: &Ty,
  pending: bool,
  mut convert: impl FnMut(&Ty, &str) -> String,
) -> String {
  match ty {
    Ty::List(_) | Ty::Dict(..) | Ty::Set(..) => {
      // A native dictionary is an ordered list of key/value pairs.
      // PyDict_Items makes that list without looking up any key.
      let (snapshot, kind, item) = match ty {
        Ty::List(item) => ("PyList_AsTuple", "PyTuple", (**item).clone()),
        Ty::Set(item, _) => ("PySequence_Tuple", "PyTuple", (**item).clone()),
        Ty::Dict(..) => (
          "PyDict_Items",
          "PyList",
          Ty::tuple(ty.parts().cloned().collect()),
        ),
        _ => unreachable!(),
      };
      let field = convert(&item, &format!("{kind}_GET_ITEM(items, i)"));
      let result = if let Ty::Set(key, frozen) = ty {
        // Goo set membership searches sorted keys. Rebuild the usual
        // portable table while the checked Python items are rooted.
        let table = Table {
          form: if *frozen {
            Collection::FrozenSet
          } else {
            Collection::Set
          },
          key: key.scalar().expect("concrete set key"),
        };
        format!(
          "eval({}u, root[0], 0, 0, INT32_MAX)",
          table.encode(Access::Collect)
        )
      } else if pending {
        "pending_dictionary(root[0])".to_owned()
      } else {
        "root[0]".to_owned()
      };
      format!(
        "  PyObject *items = checked({snapshot}(arg));
  W n = checked_size({kind}_GET_SIZE(items));
  W *root = gc_enter(1);
  root[0] = new_list(n);
  for (W i = 0; i < n; i++) push(root[0], {field});
  drop(items);
  W result = {result};
  gc_leave();
  return result;\n"
      )
    }
    Ty::Tuple(fields) => {
      let n = fields.len();
      let mut body = format!("  W *items = gc_enter({n});\n");
      for (i, field) in fields.iter().enumerate() {
        let value = convert(field, &format!("PyTuple_GET_ITEM(arg, {i})"));
        writeln!(body, "  items[{i}] = {value};").unwrap();
      }
      writeln!(
        body,
        "  W result = pack(items, {n});\n  gc_leave();\n  return result;"
      )
      .unwrap();
      body
    }
    _ => unreachable!("sequence snapshot"),
  }
}

impl Conversions {
  // Keep the Python exception boundary identical for an exported function
  // and a callback invoked later through a retained closure.
  pub(super) fn return_value(
    &mut self,
    out: &mut String,
    converter: &str,
    call: &str,
    function: &Function,
  ) {
    // A shared dictionary nested in the result can allocate a managed
    // handle during conversion. Keep the entire return value reachable
    // until the Python entry guard releases the heap.
    let call = if self.dictionaries.is_empty() {
      call
    } else {
      writeln!(out, "  W *returned = gc_enter(1);\n  returned[0] = {call};").unwrap();
      "returned[0]"
    };
    let Some(error) = function.python_result().1 else {
      writeln!(out, "  return {converter}({call});").unwrap();
      return;
    };
    writeln!(out, "  W *outcome = data({call});\n  if (outcome[0]) {{").unwrap();
    self.raise_export(out, function, error, "outcome[1]");
    writeln!(out, "  }}\n  return {converter}(outcome[1]);").unwrap();
  }

  fn raise_export(&mut self, out: &mut String, function: &Function, error: &Ty, value: &str) {
    if let Ty::Union(arms) = error {
      writeln!(out, "    switch (data({value})[0]) {{").unwrap();
      for (tag, arm) in arms.iter().enumerate() {
        writeln!(out, "    case {tag}: {{").unwrap();
        self.raise_export(out, function, arm, &format!("data({value})[1]"));
        out.push_str("    }\n");
      }
      out.push_str("    default: trap(\"invalid Result error tag\");\n    }\n");
      return;
    }
    if matches!(error, Ty::PyObject | Ty::Exception(_)) {
      writeln!(out, "    PyObject *exception = py_get({value});").unwrap();
      out.push_str(
        "    if (PyExceptionInstance_Check(exception))
      PyErr_SetObject((PyObject *)Py_TYPE(exception), exception);
    else
      PyErr_SetString(PyExc_TypeError, \"expected an exception instance in Result::Err\");
",
      );
    } else if error.is_none_error() {
      writeln!(
        out,
        "    PyErr_SetObject(PyExc_ValueError, py_text(data({value})[0]));"
      )
      .unwrap();
    } else if error.python_output() {
      // Pass tuple payloads as one argument, like ValueError(payload).
      // SetObject also chains the handled exception of the Python caller.
      let convert = self.converter(error);
      writeln!(out, "    PyErr_SetObject(PyExc_ValueError, checked(PyObject_CallOneArg(PyExc_ValueError, {convert}({value}))));").unwrap();
    } else if let Some(id) = function.python_error_format(error) {
      writeln!(
        out,
        "    PyErr_SetObject(PyExc_ValueError, py_text(f{id}(0, &{value})));"
      )
      .unwrap();
    } else {
      let message = escape(format!("Goo error of type {error}").as_bytes());
      writeln!(out, "    PyErr_SetString(PyExc_ValueError, {message});").unwrap();
    }
    out.push_str("    py_error();\n");
  }
}

/// Sort the keyword lookup table once, while preserving the argument
/// slots used by the positional implementation.
pub(super) fn keyword_dispatch(
  out: &mut String,
  params: &crate::python::Parameters,
  name: &str,
  guard: &str,
  target: &str,
  body: &str,
  defaults: Option<&str>,
) {
  let count = params.names.len();
  if count <= params.positional_only {
    // A plain METH_VARARGS wrapper discards the offending keyword from
    // its TypeError. Python callers can use that name to retry a call.
    writeln!(
      out,
      "  Py_ssize_t pos = 0;
  PyObject *key;
  if (kwargs && PyDict_Next(kwargs, &pos, &key, NULL)) {{
    if (!PyUnicode_Check(key)) return PyErr_Format(PyExc_TypeError, \"keywords must be strings\");
    return PyErr_Format(PyExc_TypeError, \"%s() got an unexpected keyword argument '%S'\", {}, key);
  }}",
      escape(name.as_bytes())
    )
    .unwrap();
    return;
  }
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
  let omitted = if params.required < count || defaults.is_some() {
    format!("PyTuple_GET_SIZE(args) < {count} || ")
  } else {
    String::new()
  };
  writeln!(
    out,
    "  }};
  if ({omitted}(kwargs && PyDict_GET_SIZE(kwargs))) return keyword_call({guard}, {target}, args, kwargs, {body}, {}, {count}, {}, {}, labels, {});",
    escape(name.as_bytes()), params.positional_only, params.required, defaults.unwrap_or("NULL"),
  ).unwrap();
}

#[derive(Default)]
pub(super) struct Conversions {
  ids: BTreeMap<(Ty, bool), usize>,
  pub(super) dictionaries: BTreeMap<Ty, usize>,
  checked_results: bool,
  result_converters: BTreeMap<Ty, usize>,
  pub definitions: String,
}

impl Conversions {
  pub fn callback(&mut self, out: &mut String, id: usize, f: &Function) {
    let (output, _) = f.python_result();
    let result = self.convert(output, true);
    writeln!(
      out,
      "static PyObject *adapter_body_{id}(PyObject *state, PyObject *args) {{
  W *slots = callback_inputs(state, args, {});",
      f.params.len()
    )
    .unwrap();
    self.return_value(out, &result, &format!("f{id}(slots[0], slots + 1)"), f);
    let params = crate::python::Parameters::new(f);
    writeln!(
      out,
      "}}
static PyObject *adapter_call_{id}(PyObject *state, PyObject *args, PyObject *kwargs) {{"
    )
    .unwrap();
    keyword_dispatch(
      out,
      &params,
      "callback",
      "callback_guard",
      "state",
      &format!("adapter_body_{id}"),
      Some("PyTuple_GET_ITEM(state, 2)"),
    );
    let doc = if params.names.is_empty() {
      None
    } else {
      params.text_signature("callback")
    }
    .map_or_else(|| "NULL".to_owned(), |s| escape(s.as_bytes()));
    writeln!(
      out,
      "  return callback_guard(state, args, adapter_body_{id});
}}
static PyMethodDef adapter_{id} = {{ \"callback\", (PyCFunction)(void (*)(void))adapter_call_{id}, METH_VARARGS | METH_KEYWORDS, {doc} }};"
    )
    .unwrap();
  }

  /// Children precede their parent. Goo nominal types cannot appear in
  /// arguments, so these fully specialized definitions are acyclic.
  pub(super) fn converter(&mut self, ty: &Ty) -> String {
    self.convert(ty, false)
  }

  // Callback returns and dynamic aggregate conversions promise their
  // caller an independent snapshot, even for captured dictionaries.
  fn convert(&mut self, ty: &Ty, snapshot: bool) -> String {
    let snapshot = snapshot && !self.dictionaries.is_empty();
    let key = (ty.clone(), snapshot);
    if let Some(id) = self.ids.get(&key) {
      return format!("to_py_{id}");
    }
    let children = ty
      .parts()
      .map(|t| self.convert(t, snapshot))
      .collect::<Vec<_>>();
    let body = match ty {
      ty if ty.python_reference() => "return checked(Py_NewRef(py_get(value)));".into(),
      Ty::NoneType => "return checked(Py_NewRef(Py_None));".into(),
      Ty::I32 => "return checked(PyLong_FromLong((int32_t)value));".into(),
      Ty::Bool => "return checked(PyBool_FromLong(value));".into(),
      Ty::Float => "return checked(PyFloat_FromDouble(unbox_float(value)));".into(),
      Ty::Complex => "return py_complex(value);".into(),
      Ty::Int => "return py_integer(value);".into(),
      Ty::Range => "return py_range(value);".into(),
      Ty::Str => "return py_text(value);".into(),
      Ty::Bytes => "return py_buffer(value, true);".into(),
      Ty::ByteArray => "return py_buffer(value, false);".into(),
      Ty::MemoryView => "return py_view(value);".into(),
      Ty::List(_) => format!("return py_list(value, {});", children[0]),
      Ty::Dict(..) if !snapshot && self.dictionaries.contains_key(ty) => {
        format!("return shared_export(value, {});", self.dictionaries[ty])
      }
      Ty::Dict(..) if !self.dictionaries.is_empty() => format!(
        "return snapshot_dictionary(value, {}, {});",
        children[0], children[1]
      ),
      Ty::Dict(..) => format!("return py_dict(value, {}, {});", children[0], children[1]),
      Ty::Set(_, frozen) => format!("return py_set(value, {}, {frozen});", children[0]),
      Ty::Union(_) => {
        let mut body = String::from("switch (data(value)[0]) {\n");
        for (tag, convert) in children.iter().enumerate() {
          writeln!(body, "    case {tag}: return {convert}(data(value)[1]);").unwrap();
        }
        body.push_str("    default: trap(\"invalid Python union tag\");\n  }");
        body
      }
      Ty::Tuple(_) => {
        let mut body = format!(
          "PyObject *tuple = checked(PyTuple_New({}));\n",
          children.len()
        );
        for (i, convert) in children.iter().enumerate() {
          writeln!(
            body,
            "  PyTuple_SET_ITEM(tuple, {i}, transfer({convert}(data(value)[{i}])));"
          )
          .unwrap();
        }
        body.push_str("  return tuple;");
        body
      }
      // A diverging argument never reaches this expression.
      Ty::Never => "trap(\"unreachable Python argument\");".into(),
      _ => unreachable!("the checker rejects this Python argument type"),
    };
    let id = self.ids.len();
    self.ids.insert(key, id);
    let name = format!("to_py_{id}");
    writeln!(
      self.definitions,
      "static PyObject *{name}(W value) {{\n  {body}\n}}"
    )
    .unwrap();
    name
  }

  fn checked_result(&mut self, value: u32, ty: &Ty, message: &str) -> String {
    self.require_results();
    self.result_value(&format!("py_get(r[{value}])"), ty, message)
  }

  fn require_results(&mut self) {
    if !self.checked_results {
      writeln!(
        self.definitions,
        "#define GOO_RESULT_LIMIT {}\n#define GOO_RESULT_RANGE {}u\n#define GOO_RESULT_VIEW {}u",
        goo_runtime::MAX_SCALAR_BYTES,
        Sequence::Range.encode(),
        Sequence::View.encode()
      )
      .unwrap();
      self.definitions.push_str(include_str!("results.c"));
      self.checked_results = true;
    }
  }

  fn result_sequence(&mut self, ty: &Ty) -> String {
    if let Some(id) = self.result_converters.get(ty) {
      return format!("result_sequence_{id}");
    }
    let body = snapshot(ty, false, |item, value| {
      self.result_value(value, item, &format!("expected {item} in Python container"))
    });
    let id = self.result_converters.len();
    self.result_converters.insert(ty.clone(), id);
    let name = format!("result_sequence_{id}");
    let size = match ty {
      Ty::List(_) => "  result_limit(PyList_GET_SIZE(arg), GOO_RESULT_LIMIT / sizeof(W));".into(),
      Ty::Dict(..) => "  result_limit(PyDict_GET_SIZE(arg), GOO_RESULT_LIMIT / sizeof(W));".into(),
      Ty::Set(..) => "  result_limit(PySet_GET_SIZE(arg), GOO_RESULT_LIMIT / sizeof(W));".into(),
      Ty::Tuple(fields) => format!(
        "  if (PyTuple_GET_SIZE(arg) != {0}) {{
    PyErr_SetString(PyExc_TypeError, \"expected tuple of length {0}\");
    py_error();
  }}",
        fields.len()
      ),
      _ => unreachable!(),
    };
    writeln!(
      self.definitions,
      "static W {name}(PyObject *arg) {{\n{size}\n{body}}}"
    )
    .unwrap();
    name
  }

  fn result_union(&mut self, ty: &Ty, members: &[Ty]) -> String {
    if let Some(id) = self.result_converters.get(ty) {
      return format!("result_union_{id}");
    }
    let body = union_input(members, "message", |member| {
      let value = self.result_value("arg", member, &format!("expected {member}"));
      (self.dictionaries.get(member).copied(), value)
    });
    let id = self.result_converters.len();
    self.result_converters.insert(ty.clone(), id);
    let name = format!("result_union_{id}");
    writeln!(
      self.definitions,
      "static W {name}(PyObject *arg, const char *message) {{\n{body}}}"
    )
    .unwrap();
    name
  }

  fn result_value(&mut self, value: &str, ty: &Ty, message: &str) -> String {
    if let Some(check) = instance(value, ty, message) {
      return check;
    }
    if let Some(&id) = self.dictionaries.get(ty) {
      let snapshot = self.result_sequence(ty);
      return format!(
        "shared_result({value}, {id}, {snapshot}, {})",
        escape(message.as_bytes())
      );
    }
    let sequence;
    let (class, convert) = match ty {
      Ty::PyObject => return format!("py_hold(Py_NewRef({value}))"),
      Ty::Union(members) => {
        let function = self.result_union(ty, members);
        return format!("{function}({value}, {})", escape(message.as_bytes()));
      }
      Ty::List(_) | Ty::Tuple(_) | Ty::Dict(..) | Ty::Set(..) => {
        sequence = self.result_sequence(ty);
        let class = match ty {
          Ty::List(_) => "&PyList_Type",
          Ty::Dict(..) => "&PyDict_Type",
          Ty::Set(_, false) => "&PySet_Type",
          Ty::Set(_, true) => "&PyFrozenSet_Type",
          _ => "&PyTuple_Type",
        };
        (class, sequence.as_str())
      }
      Ty::NoneType => ("Py_TYPE(Py_None)", ""),
      Ty::I32 => ("&PyLong_Type", "result_i32"),
      Ty::Int => ("&PyLong_Type", "result_integer"),
      Ty::Bool => ("&PyBool_Type", "from_py_bool"),
      Ty::Float => ("&PyFloat_Type", "from_py_float"),
      Ty::Complex => ("&PyComplex_Type", "from_py_complex"),
      Ty::Str => ("&PyUnicode_Type", "result_text"),
      Ty::Bytes => ("&PyBytes_Type", "result_bytes"),
      Ty::ByteArray => ("&PyByteArray_Type", "result_bytes"),
      Ty::Range => ("&PyRange_Type", "result_range"),
      Ty::MemoryView => ("&PyMemoryView_Type", "result_view"),
      _ => unreachable!("checked Python binding result"),
    };
    let message = escape(message.as_bytes());
    let exact = format!("exact_result({value}, {class}, {message})");
    if *ty == Ty::NoneType {
      format!("((void){exact}, 0u)")
    } else {
      format!("{convert}({exact})")
    }
  }

  fn positional(&mut self, arg: &PythonArg) -> String {
    format!(
      "(GooArg){{r[{}], {}, NULL}}",
      arg.reg,
      self.converter(&arg.ty)
    )
  }

  pub fn expression(&mut self, op: &PythonOp, last: &mut Vec<Reg>) -> String {
    match op {
      PythonOp::Dictionary { entries, ty } => self.dictionary(*entries, ty),
      PythonOp::BoxValue {
        value: arg,
        snapshot_dictionaries,
      } => {
        format!(
          "py_hold(transfer({}(r[{}])))",
          self.convert(&arg.ty, *snapshot_dictionaries),
          arg.reg
        )
      }
      PythonOp::Imported(path) => format!("py_imported({})", escape(path.as_bytes())),
      PythonOp::Matches { value, ty } => {
        let arg = format!("py_get(r[{value}])");
        if let Some(path) = ty.python_class() {
          format!("py_is_instance({arg}, {})", escape(path.as_bytes()))
        } else if let Ty::Exception(kind) = ty {
          format!(
            "PyObject_TypeCheck({arg}, (PyTypeObject *)PyExc_{})",
            kind.name()
          )
        } else if let Some(id) = self.dictionaries.get(ty) {
          format!("Py_IS_TYPE({arg}, (PyTypeObject *)dictionary_class({id}))")
        } else {
          exact_input(ty, &arg)
        }
      }
      PythonOp::Subclass { child, parent } => format!(
        "py_is_subclass({}, {})",
        escape(child.as_bytes()),
        escape(parent.as_bytes())
      ),
      PythonOp::RequireOverload { choice, name } => {
        format!(
          "py_require_overload(r[{choice}], {})",
          escape(name.as_bytes())
        )
      }
      PythonOp::Iter(source) => format!("py_hold(PyObject_GetIter(py_get(r[{source}])))"),
      PythonOp::Unpack(source, width) => format!("py_unpack(r[{source}], {width}, 0, 0)"),
      PythonOp::UnpackRest(source, before, after) => {
        format!("py_unpack(r[{source}], {before}, 1, {after})")
      }
      PythonOp::IterEnd => "0u".into(),
      PythonOp::Next(cursor, _) => format!("py_next(r[{cursor}])"),
      PythonOp::IsEnd(item, end) => format!("(r[{item}] == r[{end}])"),
      PythonOp::Unary(op, value) => {
        let function = match op {
          Unary::Neg => "PyNumber_Negative",
          Unary::BitNot => "PyNumber_Invert",
          Unary::Not => unreachable!("truth tests require bool"),
        };
        format!("py_hold({function}(py_get(r[{value}])))")
      }
      PythonOp::Binary(op, left, right) => {
        use Binary::*;
        let function = match op {
          Eq => "Py_EQ",
          Ne => "Py_NE",
          Lt => "Py_LT",
          Le => "Py_LE",
          Gt => "Py_GT",
          Ge => "Py_GE",
          Add => "PyNumber_Add",
          Sub => "PyNumber_Subtract",
          Mul => "PyNumber_Multiply",
          Div => "PyNumber_TrueDivide",
          Rem => "PyNumber_Remainder",
          Pow => "py_power",
          Shl => "PyNumber_Lshift",
          Shr => "PyNumber_Rshift",
          BitAnd => "PyNumber_And",
          BitOr => "PyNumber_Or",
          BitXor => "PyNumber_Xor",
          _ => unreachable!("expected a Python binary operator"),
        };
        let helper = if op.is_comparison() {
          "py_compare"
        } else {
          "py_binary"
        };
        format!(
          "{helper}({function}, {}, {})",
          self.positional(left),
          self.positional(right)
        )
      }
      PythonOp::Callback {
        adapter,
        closure,
        defaults,
      } => {
        let values = if defaults.is_empty() {
          "NULL".to_owned()
        } else {
          let args = defaults
            .iter()
            .map(|arg| self.positional(arg))
            .collect::<Vec<_>>();
          format!("(const GooArg[]){{{}}}", args.join(", "))
        };
        format!(
          "py_callback(&adapter_{adapter}, r[{closure}], {}, {values})",
          defaults.len()
        )
      }
      PythonOp::Attribute(base, name) => format!(
        "py_hold(PyObject_GetAttrString(py_get(r[{base}]), {}))",
        escape(name.as_bytes())
      ),
      PythonOp::SetAttribute(base, name, value) => format!(
        "py_set_attr(r[{base}], {}, {}(r[{}]))",
        escape(name.as_bytes()),
        self.converter(&value.ty),
        value.reg
      ),
      PythonOp::SetItem(base, key, value) => format!(
        "py_set_item(r[{base}], {}, {})",
        self.positional(key),
        self.positional(value)
      ),
      PythonOp::Slice(start, stop) => format!(
        "py_slice({}, {})",
        self.positional(start),
        self.positional(stop)
      ),
      PythonOp::Identical(base, value) => {
        // Distinct Goo handles may keep the same Python object alive.
        let reg = value.reg;
        let right = match &value.ty {
          ty if ty.is_python() => format!("py_get(r[{reg}])"),
          Ty::Bool => format!("(r[{reg}] ? Py_True : Py_False)"),
          Ty::NoneType => "Py_None".to_owned(),
          _ => unreachable!("invalid identity operand"),
        };
        format!("Py_Is(py_get(r[{base}]), {right})")
      }
      PythonOp::Contains(base, key) => format!(
        "py_contains(r[{base}], {}(r[{}]))",
        self.converter(&key.ty),
        key.reg
      ),
      PythonOp::Index(base, key) => format!(
        "py_item(r[{base}], {}(r[{}]))",
        self.converter(&key.ty),
        key.reg
      ),
      PythonOp::Repr(r) => format!("from_py_text(PyObject_Repr(py_get(r[{r}])))"),
      PythonOp::RequireCallable(value) => format!("py_callable(py_get(r[{value}]))"),
      PythonOp::Checked { value, ty, message } => self.checked_result(*value, ty, message),
      PythonOp::Convert(kind, reg) => {
        let f = match kind {
          Kind::I32 => "from_py_i32",
          Kind::Int => "from_py_int",
          Kind::Float => "from_py_float",
          Kind::Complex => "from_py_complex",
          Kind::Bool => "from_py_bool",
          Kind::Bytes => "from_py_bytes",
          Kind::Str => return format!("from_py_text(PyObject_Str(py_get(r[{reg}])))"),
          _ => unreachable!("the checker restricts explicit Python conversions"),
        };
        format!("{f}(py_get(r[{reg}]))")
      }
      PythonOp::Positional => "py_hold(PyList_New(0))".into(),
      PythonOp::Keywords => "py_hold(PyDict_New())".into(),
      PythonOp::PushArgument {
        list,
        value,
        expand,
      } => format!(
        "py_push_arg(r[{list}], {}, {})",
        self.positional(value),
        u32::from(*expand)
      ),
      PythonOp::MergeKeywords {
        dict, label, value, ..
      } => {
        let key = label
          .as_ref()
          .map_or_else(|| "NULL".into(), |name| escape(name.as_bytes()));
        format!(
          "py_merge_keywords(r[{dict}], {key}, {})",
          self.positional(value)
        )
      }
      PythonOp::CallKeywords { function, mapping } => {
        let reg = mapping.reg;
        if mapping.ty.is_python() {
          let clear = crate::link::temporaries::take_mapping(last, *function, reg);
          format!("py_call_mapping(r[{function}], &r[{reg}], {clear})")
        } else {
          debug_assert!(matches!(mapping.ty, Ty::Dict(..)));
          let convert = self.converter(&mapping.ty);
          format!("py_call_keywords(py_get(r[{function}]), {convert}(r[{reg}]))")
        }
      }
      PythonOp::CallExpanded {
        function,
        list,
        dict,
      } => format!("py_expanded_call(r[{function}], r[{list}], r[{dict}])"),
      PythonOp::Call {
        function,
        args,
        keywords,
      } => {
        if args.is_empty() {
          return format!("py_hold(PyObject_CallNoArgs(py_get(r[{function}])))");
        }
        let positional = args.len() - keywords.len();
        let mut call = format!(
          "py_call(r[{function}], {positional}, {}, (const GooArg[]){{",
          args.len()
        );
        for (i, arg) in args.iter().enumerate() {
          let name = if i < positional {
            "NULL".into()
          } else {
            escape(keywords[i - positional].as_bytes())
          };
          write!(
            call,
            "{{r[{}], {}, {name}}},",
            arg.reg,
            self.converter(&arg.ty)
          )
          .unwrap();
        }
        call.push_str("})");
        call
      }
    }
  }
}
