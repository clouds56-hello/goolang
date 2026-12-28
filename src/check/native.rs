//! Native imports use a deliberately small C ABI. No Goo handle crosses it.
use super::*;
use crate::ir::{NativeCall, NativeResource, NativeType, callables};
use std::path::PathBuf;

/// Check the reachable declarations together, including implicit release calls.
pub(super) fn validate(program: &Program) -> Result<()> {
  let mut seen = BTreeMap::new();
  let mut releases = BTreeMap::new();
  let calls = program.native_calls();
  for call in &calls {
    for r in call.resources() {
      releases.insert(r.id, call.span);
    }
  }
  for call in calls {
    if let Some(previous) = releases.get(&call.id) {
      return Err(
        call
          .span
          .error(format!(
            "native release symbol `{}` cannot be called directly",
            call.symbol
          ))
          .previous(*previous),
      );
    }
    if let Some(other) = seen.insert(call.id, call)
      && (other.params != call.params
        || other.status != call.status
        || other.checked != call.checked
        || other.result != call.result)
    {
      return Err(
        call
          .span
          .error(format!(
            "conflicting native bindings for symbol `{}`",
            call.symbol
          ))
          .previous(other.span)
          .help("Use one C ABI signature per symbol in an archive."),
      );
    }
  }
  Ok(())
}

impl Builder<'_, '_> {
  fn native_symbol(&mut self, library: &Ident, symbol: &Ident) -> Result<(PathBuf, usize)> {
    let archive = self.env.scopes.native_archive(library)?.to_owned();
    let symbols = &mut self.generated.native_symbols;
    let next = symbols.len();
    let id = *symbols
      .entry((archive.clone(), symbol.value.clone()))
      .or_insert(next);
    Ok((archive, id))
  }

  fn resource(&mut self, ty: &Ty) -> Result<Option<Box<NativeResource>>> {
    let Ty::Struct(name, _) = ty else {
      return Ok(None);
    };
    let Some(&(library, release)) = self.env.resources.get(name.as_str()) else {
      return Ok(None);
    };
    let (archive, id) = self.native_symbol(library, release)?;
    let tag = self
      .env
      .resources
      .keys()
      .position(|n| n == name.as_str())
      .unwrap();
    Ok(Some(Box::new(NativeResource {
      name: name.to_string(),
      archive,
      id,
      tag,
      release: release.value.clone(),
    })))
  }

  fn abi(&mut self, ty: &Ty, span: Span, result: bool) -> Result<NativeType> {
    Ok(match ty {
      Ty::NoneType if result => NativeType::Void,
      Ty::I32 => NativeType::I32,
      Ty::Float => NativeType::Float,
      Ty::Bool => NativeType::Bool,
      Ty::Str => NativeType::Text,
      Ty::Bytes if !result => NativeType::Bytes,
      Ty::List(item) if !result && **item == Ty::I32 => NativeType::I32Slice,
      Ty::List(item) if !result && **item == Ty::Float => NativeType::FloatSlice,
      Ty::List(item) if !result && **item == Ty::Str => NativeType::TextSlice,
      Ty::List(item) if !result && let Some(r) = self.resource(item)? => NativeType::Resources(r),
      ty if let Some(r) = self.resource(ty)? => NativeType::Resource(r),
      ty if ty.is_python() => NativeType::PyObject,
      _ => {
        let position = if result { "result" } else { "parameter" };
        return Err(
          span.error(format!("unsupported native {position} type `{ty}`"))
            .help(if result {
              "Return i32, float, bool, str, a native object, a Python reference or ()."
            } else {
              "Use a scalar, str, bytes, a native object, [i32], [float], [str], a list of native objects or a Python reference."
            }),
        );
      }
    })
  }

  pub(super) fn native_binding(
    &mut self,
    library: &Ident,
    symbol: &Ident,
    checked: bool,
    sig: &crate::resolve::Signature<'_>,
  ) -> Result<Value> {
    let (archive, id) = self.native_symbol(library, symbol)?;
    let params = sig
      .params
      .iter()
      .zip(&sig.patterns)
      .map(|(ty, pat)| self.abi(ty, pat.span, false))
      .collect::<Result<Vec<_>>>()?;
    let (result, status) = match sig.result.result_parts() {
      Some((ok, Ty::I32)) if !checked && (matches!(ok, Ty::NoneType | Ty::Float | Ty::Bool | Ty::I32) || self.resource(ok)?.is_some()) => {
        (self.abi(ok, symbol.span, true)?, true)
      }
      Some(_) => return Err(symbol.span.error(
        "a native Result requires an i32 error and an i32, float, bool, native object or () success, without `#[native(status)]`")),
      None => (self.abi(&sig.result, symbol.span, true)?, checked),
    };
    if checked && (result == NativeType::PyObject || params.contains(&NativeType::PyObject)) {
      return Err(
        symbol
          .span
          .error("Python references use Python exceptions instead of `#[native(status)]`"),
      );
    }
    let python = result == NativeType::PyObject;
    let call = NativeCall {
      id,
      library: library.value.clone(),
      symbol: symbol.value.clone(),
      span: symbol.span,
      archive,
      params,
      result,
      status,
      checked,
    };
    let args = (1..=sig.params.len() as Reg).collect();
    let op = Op::Native(Box::new(call), args);
    if python {
      let value = self.value(Ty::PyObject, op);
      if let Some(check) = callables::result_op(value.reg, &sig.result, &symbol.value) {
        return Ok(self.value(sig.result.clone(), check));
      }
      return Ok(value);
    }
    Ok(self.value(sig.result.clone(), op))
  }
}
