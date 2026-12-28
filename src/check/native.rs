//! Native imports use a deliberately small C ABI. No Goo handle crosses it.
use super::*;
use crate::ir::{NativeCall, NativeType, callables};

/// Different archives have independent symbol tables. Multiple Goo
/// declarations of the same entry point must agree on its C ABI.
pub(super) fn validate(program: &Program) -> Result<()> {
  let mut seen = BTreeMap::new();
  for call in program.native_calls() {
    if let Some(other) = seen.insert(call.id, call)
      && (other.params != call.params || other.status != call.status || other.result != call.result)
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

fn abi(ty: &Ty, span: Span, result: bool) -> Result<NativeType> {
  Ok(match ty {
    Ty::NoneType if result => NativeType::Void,
    Ty::I32 => NativeType::I32,
    Ty::Float => NativeType::Float,
    Ty::Bool => NativeType::Bool,
    Ty::Bytes if !result => NativeType::Bytes,
    Ty::List(item) if !result && **item == Ty::I32 => NativeType::I32Slice,
    ty if ty.is_python() => NativeType::PyObject,
    _ => {
      let position = if result { "result" } else { "parameter" };
      return Err(
        span
          .error(format!("unsupported native {position} type `{ty}`"))
          .help(if result {
            "Return i32, float, bool, a Python reference or ()."
          } else {
            "Use i32, float, bool, bytes, [i32] or a Python reference."
          }),
      );
    }
  })
}

impl Builder<'_, '_> {
  pub(super) fn native_binding(
    &mut self,
    library: &Ident,
    symbol: &Ident,
    sig: &crate::resolve::Signature<'_>,
  ) -> Result<Value> {
    let archive = self.env.scopes.native_archive(library)?.to_owned();
    let params = sig
      .params
      .iter()
      .zip(&sig.patterns)
      .map(|(ty, pat)| abi(ty, pat.span, false))
      .collect::<Result<Vec<_>>>()?;
    let (result, status) = match sig.result.result_parts() {
      Some((ok @ (Ty::NoneType | Ty::Float | Ty::Bool | Ty::I32), Ty::I32)) => {
        (abi(ok, symbol.span, true)?, true)
      }
      Some(_) => {
        return Err(
          symbol
            .span
            .error("a native Result requires an i32 error and an i32, float, bool or () success"),
        );
      }
      None => (abi(&sig.result, symbol.span, true)?, false),
    };
    let symbols = &mut self.generated.native_symbols;
    let next = symbols.len();
    let id = *symbols
      .entry((archive.clone(), symbol.value.clone()))
      .or_insert(next);
    let call = NativeCall {
      id,
      library: library.value.clone(),
      symbol: symbol.value.clone(),
      span: symbol.span,
      archive,
      params,
      result,
      status,
    };
    let args = (1..=sig.params.len() as Reg).collect();
    let op = Op::Native(Box::new(call), args);
    if result == NativeType::PyObject {
      let value = self.value(Ty::PyObject, op);
      if let Some(check) = callables::result_op(value.reg, &sig.result, &symbol.value) {
        return Ok(self.value(sig.result.clone(), check));
      }
      return Ok(value);
    }
    Ok(self.value(sig.result.clone(), op))
  }
}
