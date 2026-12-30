//! Source-oriented high-level intermediate representation.
//!
//! A tree belongs to one checked declaration. Call targets index the original
//! declarations, including ones removed from the executable by the linker.
//! Types use the declaration's own generic parameter names.

use crate::{Span, ir::TypeRequirements};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Default, Serialize)]
pub struct Program {
  /// Indices used by spans, including dependencies and standard modules.
  pub files: BTreeMap<usize, String>,
  pub functions: Vec<Function>,
  /// Function indices here refer to HIR declarations, before linking.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub type_requirements: Vec<TypeRequirements>,
}

#[derive(Debug, Serialize)]
pub struct Function {
  pub name: String,
  pub signature: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub target: Option<crate::syntax::FunctionTarget>,
  pub span: Span,
  pub params: Vec<Parameter>,
  pub result: String,
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub implicit_python_result: bool,
  /// Index in the accompanying linked IR, if the body is reachable.
  pub linked_function: Option<usize>,
  pub body: Node,
}

#[derive(Debug, Serialize)]
pub struct Parameter {
  pub pattern: String,
  pub span: Span,
  pub ty: String,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub default: Option<Node>,
}

#[derive(Debug, Serialize)]
pub struct Node {
  pub kind: &'static str,
  pub span: Span,
  /// Lexical expansion context. A copied argument keeps its own context.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub expansion: Option<u32>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub label: Option<String>,
  /// The type produced by this expression before any implicit adaptation.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub ty: Option<String>,
  /// Direct kernel buffer effects. Nested expressions keep their own accesses.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub effects: Vec<crate::ir::tile::Effect>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub coerced_to: Option<String>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub dispatch: Option<Dispatch>,
  #[serde(skip_serializing_if = "Option::is_none")]
  pub target: Option<Target>,
  /// Possible specializations of a call resolved by argument tests.
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub alternatives: Vec<Target>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  pub children: Vec<Node>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Dispatch {
  Python,
  WrappingI32,
  Primitive,
  Function,
  Multi,
  Indirect,
  Concatenation,
}

#[derive(Clone, Debug, Serialize)]
pub struct Target {
  pub declaration: usize,
  #[serde(skip_serializing_if = "BTreeMap::is_empty")]
  pub type_arguments: BTreeMap<String, String>,
}
