//! Link trusted C ABI archives. The compiler never runs package build steps.
use super::*;
use crate::ir::{NativeCall, NativeType};
use std::{
  collections::{BTreeMap, BTreeSet},
  path::{Path, PathBuf},
};

// Outside both the goo_* public export set and the ASCII identifiers
// accepted from binding authors. A library may even export "main".
fn link_name(id: usize) -> String {
  format!("goo.import.{id}")
}

fn run(tool: &str, command: &mut Command, archive: &Path) -> Result<Vec<u8>, String> {
  let output = command
    .output()
    .map_err(|e| format!("cannot launch {tool} for {}: {e}", archive.display()))?;
  if !output.status.success() {
    return Err(format!(
      "cannot link native archive {} with {tool}: {}",
      archive.display(),
      String::from_utf8_lossy(&output.stderr).trim()
    ));
  }
  Ok(output.stdout)
}

// A Rust staticlib can include its own standard library and panic runtime.
// Extract the needed objects as one relocatable unit, then make everything
// private except the selected, renamed entry points. Using the original
// names in the final link could also resolve a missing function from libc.
fn prepare(
  path: &Path,
  symbols: BTreeMap<&str, usize>,
  dir: &Path,
  index: usize,
) -> Result<PathBuf, String> {
  if !path.is_file() {
    return Err(format!(
      "missing native archive {}. Build the library before linking.",
      path.display()
    ));
  }
  let raw = dir.join("imports.o");
  let object = dir.join(format!("imports_{index}.o"));
  let mut extract = Command::new("ld");
  extract.args(["-r", "--gc-sections"]);
  let mut isolate = Command::new("objcopy");
  for (symbol, id) in &symbols {
    extract.arg(format!("--require-defined={symbol}"));
    let private = link_name(*id);
    isolate
      .arg(format!("--redefine-sym={symbol}={private}"))
      .arg(format!("--keep-global-symbol={private}"));
  }
  run("ld", extract.arg(path).arg("-o").arg(&raw), path)?;
  run("objcopy", isolate.arg(&raw).arg(&object), path)?;
  let names = run(
    "nm",
    Command::new("nm")
      .args(["-g", "--defined-only", "-P", "--no-demangle"])
      .arg(&object),
    path,
  )?;
  let text = String::from_utf8_lossy(&names);
  let functions = text
    .lines()
    .filter_map(|line| {
      let mut fields = line.split_ascii_whitespace();
      let name = fields.next()?;
      matches!(fields.next(), Some("T" | "W")).then_some(name)
    })
    .collect::<BTreeSet<_>>();
  for (symbol, id) in symbols {
    if !functions.contains(link_name(id).as_str()) {
      return Err(format!(
        "native archive {} does not define function `{symbol}`",
        path.display()
      ));
    }
  }
  Ok(object)
}

pub(super) fn configure(
  command: &mut Command,
  program: &Program,
  dir: &Path,
) -> Result<(), String> {
  let mut archives = BTreeMap::<_, BTreeMap<_, _>>::new();
  for call in program.native_calls() {
    archives
      .entry(&call.archive)
      .or_default()
      .insert(call.symbol.as_str(), call.id);
    for r in call.resources() {
      archives
        .entry(&r.archive)
        .or_default()
        .insert(r.release.as_str(), r.id);
    }
  }
  if !archives.is_empty() {
    for (index, (archive, symbols)) in archives.into_iter().enumerate() {
      command.arg(prepare(archive, symbols, dir, index)?);
    }
    command.args([
      "-Wl,--push-state,--as-needed",
      "-lstdc++",
      "-Wl,--pop-state",
    ]);
  }
  Ok(())
}

fn c_type(ty: &NativeType, result: bool) -> &'static str {
  match ty {
    NativeType::Void => "void",
    NativeType::Bool => "bool",
    NativeType::I32 => "int32_t",
    NativeType::Float => "double",
    NativeType::Text if result => "NativeText",
    NativeType::Text | NativeType::Bytes => "const uint8_t *, size_t",
    NativeType::FloatSlice => "const double *, size_t",
    NativeType::TextSlice => "const NativeText *, size_t",
    NativeType::Resource(_) => "void *",
    NativeType::Resources(_) => "void *const *, size_t",
    NativeType::I32Slice => "const int32_t *, size_t",
    NativeType::PyObject => "PyObject *",
  }
}

fn argument(ty: &NativeType, i: usize) -> String {
  match ty {
    NativeType::Void => unreachable!(),
    NativeType::Bool => format!("a{i} != 0"),
    NativeType::I32 => format!("(int32_t)a{i}"),
    NativeType::Float => format!("unbox_float(a{i})"),
    NativeType::FloatSlice | NativeType::TextSlice | NativeType::Resources(_) => {
      format!("items{i}, data(a{i})[0]")
    }
    NativeType::Resource(r) => format!("native_object(a{i}, {})", r.tag),
    NativeType::Text | NativeType::Bytes => format!("octets(data(a{i})), data(a{i})[0]"),
    NativeType::I32Slice => format!("(const int32_t *)(data(a{i}) + 1), data(a{i})[0]"),
    NativeType::PyObject => format!("py_get(a{i})"),
  }
}

fn parameters(args: Vec<String>) -> String {
  if args.is_empty() {
    "void".into()
  } else {
    args.join(", ")
  }
}

pub(super) fn definitions(out: &mut String, program: &Program) {
  let calls = program.native_calls();
  if calls.is_empty() {
    return;
  }
  out.push_str(include_str!("bindings.c"));
  let mut seen = BTreeSet::new();
  for r in calls.iter().flat_map(|call| call.resources()) {
    if seen.insert(r.id) {
      writeln!(
        out,
        "extern void release_{}(void *) __asm__(\"{}\") __attribute__((visibility(\"hidden\")));",
        r.id,
        link_name(r.id)
      )
      .unwrap();
    }
  }
  for call in calls {
    let name = call.id;
    if !seen.insert(name) {
      continue;
    }
    let args = &call.params;
    let ty = c_type(&call.result, true);
    let ret = if call.status { "int32_t" } else { ty };
    let output = call.status && call.result != NativeType::Void;
    let mut params: Vec<_> = args.iter().map(|ty| c_type(ty, false).to_owned()).collect();
    if output {
      params.push(format!("{ty} *"));
    }
    let params = parameters(params);
    writeln!(out, "extern {ret} foreign_{name}({params}) __asm__(\"{}\") __attribute__((visibility(\"hidden\")));", link_name(name)).unwrap();
    let params = parameters((0..args.len()).map(|i| format!("W a{i}")).collect());
    writeln!(out, "static W native_{name}({params}) {{").unwrap();
    let mut temps = Vec::new();
    for (i, ty) in args.iter().enumerate() {
      match ty {
        NativeType::TextSlice => {
          writeln!(out, "  NativeText *items{i} = native_texts(a{i});").unwrap()
        }
        NativeType::FloatSlice => {
          writeln!(out, "  double *items{i} = native_floats(a{i});").unwrap()
        }
        NativeType::Resources(r) => {
          writeln!(out, "  void **items{i} = native_objects(a{i}, {});", r.tag).unwrap()
        }
        _ => continue,
      }
      temps.push(i);
    }
    let mut input = args
      .iter()
      .enumerate()
      .map(|(i, t)| argument(t, i))
      .collect::<Vec<_>>();
    if output {
      writeln!(out, "  {ty} result = {{0}};").unwrap();
      input.push("&result".into());
    }
    let input = input.join(", ");
    let save = if call.status {
      "int32_t status = ".into()
    } else if call.result == NativeType::Void {
      String::new()
    } else {
      format!("{ret} result = ")
    };
    writeln!(out, "  {save}foreign_{name}({input});").unwrap();
    for i in temps {
      writeln!(out, "  free(items{i});").unwrap();
    }
    if call.checked {
      out.push_str("  native_status(status);\n");
    }
    if call.result == NativeType::PyObject {
      out.push_str("  if (!result && !PyErr_Occurred()) PyErr_SetString(PyExc_SystemError, \"native function returned NULL without an exception\");\n");
      out.push_str("  if (PyErr_Occurred()) { Py_XDECREF(result); py_error(); }\n");
    } else if args.contains(&NativeType::PyObject) {
      out.push_str("  if (PyErr_Occurred()) py_error();\n");
    }
    let hold;
    let result = match &call.result {
      NativeType::Void => "0",
      NativeType::I32 | NativeType::Bool => "(W)result",
      NativeType::Float => "box_float(result)",
      NativeType::PyObject => "py_hold(result)",
      NativeType::Text => "native_text(result)",
      NativeType::Resource(r) => {
        hold = format!("native_hold(result, {}, release_{})", r.tag, r.id);
        &hold
      }
      NativeType::Bytes
      | NativeType::I32Slice
      | NativeType::FloatSlice
      | NativeType::TextSlice
      | NativeType::Resources(_) => unreachable!(),
    };
    if call.status && !call.checked {
      // Keep a boxed success rooted across allocation of the Result.
      out.push_str("  W *pair = gc_enter(2);\n  pair[0] = status != 0;\n");
      writeln!(out, "  pair[1] = status ? (W)status : {result};").unwrap();
      out.push_str("  W tagged = pack(pair, 2);\n  gc_leave();\n  return tagged;\n}\n");
    } else {
      writeln!(out, "  return {result};\n}}").unwrap();
    }
  }
}

pub(super) fn expression(call: &NativeCall, args: &[Reg]) -> String {
  let args = args
    .iter()
    .map(|r| format!("r[{r}]"))
    .collect::<Vec<_>>()
    .join(", ");
  format!("native_{}({args})", call.id)
}
