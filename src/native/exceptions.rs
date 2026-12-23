//! Translate the shared exception class numbers into the current host's
//! representation. Keep the table in one place for runtime and filter use.
use super::*;
use goo_runtime::ExceptionKind;

pub(super) fn runtime(out: &mut String, hosted: bool) {
  for &kind in ExceptionKind::ALL {
    writeln!(out, "#define GOO_{} {}", kind.name(), kind as u8).unwrap();
  }
  out.push_str(include_str!("runtime.c"));
  out.push_str("static const char *exception_message(W kind) {\n  switch (kind) {\n");
  for &kind in ExceptionKind::ALL {
    writeln!(
      out,
      "  case GOO_{}: return \"{}\";",
      kind.name(),
      kind.message()
    )
    .unwrap();
  }
  out.push_str("  default: trap(\"invalid exception kind\");\n  }\n}\n");
  if hosted {
    out.push_str("static PyObject *exception_class(W kind) {\n  switch (kind) {\n");
    for &kind in ExceptionKind::ALL {
      writeln!(out, "  case GOO_{0}: return PyExc_{0};", kind.name()).unwrap();
    }
  } else {
    out.push_str("static const char *exception_name(W kind) {\n  switch (kind) {\n");
    for &kind in ExceptionKind::ALL {
      writeln!(out, "  case GOO_{0}: return \"{0}\";", kind.name()).unwrap();
    }
  }
  out.push_str("  default: trap(\"invalid exception kind\");\n  }\n}\n");
  if !hosted {
    out.push_str("static W exception_text(const char *s) { return buffer(s, (W)strlen(s)); }\n");
  }
}

pub(super) fn matches(error: Reg, kind: ExceptionKind, hosted: bool) -> String {
  if hosted {
    return format!(
      "PyErr_GivenExceptionMatches(py_get(r[{error}]), PyExc_{})",
      kind.name()
    );
  }
  ExceptionKind::ALL
    .iter()
    .filter(|&&candidate| kind.accepts(candidate))
    .map(|candidate| format!("r[{error}] == GOO_{}", candidate.name()))
    .collect::<Vec<_>>()
    .join(" || ")
}
