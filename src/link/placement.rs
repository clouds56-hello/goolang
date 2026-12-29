//! Separate a checked Python module from its compiled functions. Work on
//! function IDs throughout, including calls hidden inside closures. Source
//! names are neither globally unique nor necessarily valid export names.

use super::{body_targets, reachable, select, walk};
use crate::{
  Diagnostic,
  ir::{Function, Inst, Op, Program, PythonDefaults},
  syntax::FunctionTarget,
  types::Ty,
};
use std::borrow::Cow;

fn transferable(ty: &Ty, target: FunctionTarget) -> bool {
  match ty {
    Ty::List(_) | Ty::Tuple(_) => ty.parts().all(|part| transferable(part, target)),
    _ => ty.scalar().is_some() || target == FunctionTarget::Native && ty.python_reference(),
  }
}

fn needs_python(ty: &Ty) -> bool {
  ty.is_python() || ty.parts().any(needs_python)
}

fn wasm_restriction(f: &mut Function) -> Option<&'static str> {
  if f.params.iter().chain([&f.result]).any(needs_python) {
    return Some("a Python reference");
  }
  let mut reason = None;
  walk(&mut f.body, &mut |inst| {
    if reason.is_none() {
      reason = match inst {
        Inst::With(..) | Inst::Set(_, Op::Python(_)) => Some("a Python operation"),
        Inst::Set(_, Op::Native(..)) => Some("a native binding"),
        Inst::Set(_, Op::Host(..)) | Inst::Write(_) => Some("host I/O"),
        Inst::Finally(..) | Inst::Catch { .. } => Some("an exception handler"),
        _ => None,
      };
    }
  });
  reason
}

/// Check all declarations, even before linking drops unused functions.
/// Export-only defaults stay in Python. A default used by a Goo call is
/// already part of its caller's body.
pub(crate) fn validate(functions: &mut [Function]) -> Result<(), Diagnostic> {
  for f in functions.iter() {
    let Some(target) = f.target else { continue };
    for ty in f.params.iter().chain([&f.result]) {
      if !transferable(ty, target) {
        let help = match target {
          FunctionTarget::Wasm => {
            "Use scalars, lists or tuples of portable values. Keep Python objects in the host."
          }
          FunctionTarget::Native => "Use scalars, lists, tuples or live Python references.",
        };
        return Err(
          f.span
            .error(format!(
              "type `{ty}` cannot cross the `#[target({})]` boundary of `{}`",
              target.name(),
              f.name
            ))
            .help(help),
        );
      }
    }
  }
  for target in [FunctionTarget::Native, FunctionTarget::Wasm] {
    let mut pending: Vec<_> = functions
      .iter()
      .enumerate()
      .filter(|(_, f)| f.target == Some(target))
      .map(|(id, _)| (id, id))
      .collect();
    if pending.is_empty() {
      continue;
    }
    let mut seen = vec![false; functions.len()];
    while let Some((root, id)) = pending.pop() {
      if std::mem::replace(&mut seen[id], true) {
        continue;
      }
      let reason = if let Some(other) = functions[id].target
        && other != target
      {
        Some(format!("a `#[target({})]` function", other.name()))
      } else if target == FunctionTarget::Wasm {
        wasm_restriction(&mut functions[id]).map(str::to_owned)
      } else {
        None
      };
      if let Some(reason) = reason {
        let f = &functions[root];
        let dependency = if id == root {
          String::new()
        } else {
          format!(" through `{}`", functions[id].name)
        };
        return Err(
          f.span
            .error(format!(
              "`#[target({})]` function `{}` cannot use {reason}{dependency}",
              target.name(),
              f.name
            ))
            .help("Keep that operation in a host function and pass the result as an argument."),
        );
      }
      body_targets(&mut functions[id].body, |&mut callee| {
        pending.push((root, callee))
      });
    }
  }
  Ok(())
}

pub(crate) struct Parts<'a> {
  pub host: Cow<'a, Program>,
  pub native: Option<Program>,
  pub wasm: Option<Program>,
}

impl<'a> Parts<'a> {
  pub fn new(program: &'a Program) -> Self {
    if program.functions.iter().all(|f| f.target.is_none()) {
      return Self {
        host: Cow::Borrowed(program),
        native: None,
        wasm: None,
      };
    }

    // Keep the original signature and export metadata. Only the public
    // entry and ordinary host calls need to go through the bridge.
    let mut host = program.clone();
    for f in &mut host.functions {
      if f.target.is_some() {
        f.body.clear();
        f.result_slots.clear();
        f.locals = f.params.len() as u32 + 1;
      }
    }
    if let Some(imports) = &mut host.python_imports {
      imports.clear();
    }
    let (live, _) = reachable(&mut host);
    let order: Vec<_> = (0..live.len()).filter(|&i| live[i]).collect();
    let native = guest(program, FunctionTarget::Native, &order);
    let wasm = guest(program, FunctionTarget::Wasm, &order);
    let host = Cow::Owned(select(host, order, live.len()).0);
    Self { host, native, wasm }
  }

  pub fn check(&self) -> Result<(), String> {
    self.host.reject_native("CPython bytecode")?;
    if (self.wasm.is_some() || self.native.is_some()) && crate::native::check_host().is_err() {
      return Err(
        "a Python module with native or Wasm functions currently requires little-endian Linux"
          .into(),
      );
    }
    if let Some(native) = &self.native {
      crate::native::check_extension(native)?;
    }
    if let Some(wasm) = &self.wasm {
      crate::wasm::check_target(wasm)?;
    }
    Ok(())
  }
}

fn guest(program: &Program, target: FunctionTarget, host_ids: &[usize]) -> Option<Program> {
  if !host_ids
    .iter()
    .any(|&id| program.functions[id].target == Some(target))
  {
    return None;
  }
  let mut guest = program.clone();
  guest.entry = None;
  guest.constants.clear();
  guest.type_requirements.clear();
  guest.tiles.clear();
  guest.unannotated_function = None;
  guest.python_imports = (target == FunctionTarget::Native).then(Default::default);
  for f in &mut guest.functions {
    if f.public {
      f.python_error_formats.clear();
    }
    f.public = false;
    f.python_defaults = PythonDefaults::None;
    f.python_method = false;
  }
  for (slot, &id) in host_ids.iter().enumerate() {
    let f = &mut guest.functions[id];
    if f.target == Some(target) {
      f.public = true;
      f.name = format!("f{slot}");
      f.parameter_labels.clear();
    }
  }
  let (live, _) = reachable(&mut guest);
  let order = (0..live.len()).filter(|&i| live[i]).collect();
  Some(select(guest, order, live.len()).0)
}
