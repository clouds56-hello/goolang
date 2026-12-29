//! A readable view of the actual CPython instructions emitted for Goo functions.
//! The module initializer and Python calling convention wrappers are left out.

use super::{assembler::Byte, *};
use std::fmt::Write;

#[derive(serde::Serialize)]
pub struct FunctionListing {
  pub name: String,
  pub bytes: usize,
  pub body: String,
}

/// Produce the .pyc and a listing for each host function. Execution uses
/// the same companions and dependencies as [distribution_for].
pub fn inspect(program: &Program, version: Version) -> Result<(Vec<u8>, Vec<FunctionListing>)> {
  let mut functions = Vec::new();
  let parts = crate::link::placement::Parts::new(program);
  let suffix = bundle::distribution_host(&parts).map(|(suffix, _)| suffix);
  let bytes = emit_module(&parts, version, None, suffix, Some(&mut functions))?;
  Ok((bytes, functions))
}

fn mnemonic(op: Byte) -> String {
  match op {
    BinarySubscript => "BINARY_SUBSCR".into(),
    StoreSubscript => "STORE_SUBSCR".into(),
    CallIntrinsic1 => "CALL_INTRINSIC_1".into(),
    _ => {
      let mut text = String::new();
      for c in format!("{op:?}").chars() {
        if c.is_ascii_uppercase() && !text.is_empty() {
          text.push('_');
        }
        text.push(c.to_ascii_uppercase());
      }
      text
    }
  }
}

fn constant(value: &Constant) -> String {
  match value {
    Constant::Data(value) => match value {
      Literal::None => "None".into(),
      Literal::Ellipsis => "...".into(),
      Literal::Bool(true) => "True".into(),
      Literal::Bool(false) => "False".into(),
      Literal::Int(n) => n.to_string(),
      Literal::Float(bits) => f64::from_bits(*bits).to_string(),
      Literal::Text(s) if s.len() <= 96 => format!("{s:?}"),
      Literal::Text(s) => format!("<str of {} bytes>", s.len()),
      Literal::Bytes(b) => format!("<{} bytes>", b.len()),
      Literal::StringTuple(keys) => format!("<{} names>", keys.len()),
      Literal::Long(..) => "<int>".into(),
      Literal::Complex(..) => "<complex>".into(),
    },
    Constant::Function(f) => format!("<code {}>", f.name),
  }
}

pub(super) fn instruction(out: &mut String, code: &Code, offset: usize, op: Byte, arg: u32) {
  let name = mnemonic(op);
  let index = arg as usize;
  let note = match op {
    LoadConst | KwNames => code.constants.get(index).map(constant),
    LoadGlobal | LoadAttr => code.names.get(index >> 1).cloned(),
    LoadName | StoreName | ImportName | StoreAttr => code.names.get(index).cloned(),
    LoadFastCheck | StoreFast | DeleteFast => Some(format!("v{arg}")),
    _ => None,
  };
  let _ = write!(out, "{offset:>5}  {name:<23} {arg:>5}");
  if let Some(note) = note {
    let _ = write!(out, "  {note}");
  }
  out.push('\n');
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::Package;

  #[test]
  fn the_listing_matches_the_normal_bytecode_for_every_minor() {
    let p = Package::single("fn main() { println(square(6)); } fn square(x: i32) -> i32 { x*x }");
    let program = p.check().unwrap();
    for version in [Version::Py312, Version::Py313, Version::Py314] {
      let (bytes, functions) = inspect(&program, version).unwrap();
      assert_eq!(bytes, emit_for(&program, version).unwrap());
      assert_eq!(functions.len(), 2);
      for (listing, fun) in functions.iter().zip(&program.functions) {
        assert_eq!(listing.name, fun.name);
        let mut rows = listing.body.lines();
        assert!(rows.next().unwrap().trim_start().starts_with("0  RESUME"));
        let last = rows.next_back().unwrap().split_whitespace().next().unwrap();
        assert_eq!(last.parse::<usize>().unwrap() + 2, listing.bytes);
        assert!(listing.body.contains("RETURN_VALUE"));
      }
    }
  }
}
