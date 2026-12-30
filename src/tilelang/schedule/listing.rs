//! Device values are f32, including explicit conversions from a row index.
use super::*;
use std::fmt::Write;

struct Names<'a> {
  schedule: &'a Schedule,
  buffers: BTreeMap<&'a str, &'a Buffer>,
  scalars: Vec<&'a str>,
}

impl Schedule {
  pub(in crate::tilelang) fn listing(
    &self,
    out: &mut String,
    signature: &Signature,
    framework: Framework,
  ) {
    let names = Names {
      schedule: self,
      buffers: self.buffers.iter().map(|b| (b.name.as_str(), b)).collect(),
      scalars: signature
        .parameters
        .iter()
        .filter_map(|(name, ty)| (*ty == Input::Float).then_some(name.as_str()))
        .collect(),
    };
    let threads = preview::threads(framework, self.threads.unwrap_or(128));
    writeln!(out, "  grid {} in {}{threads}", self.row, self.grid).unwrap();
    for buf in &self.buffers {
      if matches!(buf.space, Space::Input | Space::Output) {
        writeln!(out, "  {}: {}", buf.name, buf.ty()).unwrap();
      }
    }
    names.body(out, &self.body, None);
    let output = self
      .buffers
      .iter()
      .find(|b| b.space == Space::Output)
      .unwrap();
    writeln!(out, "  return {}", output.name).unwrap();
  }
}

impl Names<'_> {
  fn address(&self, name: &str, column: Option<&str>) -> String {
    let buf = self.buffers[name];
    let row = &self.schedule.row;
    let col = column.unwrap_or("..");
    match (buf.space, buf.shape.len()) {
      (_, 2) => format!("{name}[{row}, {col}]"),
      (Space::Input, _) => format!("{name}[{col}]"),
      (Space::Output, _) => format!("{name}[{row}]"),
      _ => column.map_or_else(|| name.into(), |j| format!("{name}[{j}]")),
    }
  }

  fn body(&self, out: &mut String, ops: &[Op], column: Option<&str>) {
    let pad = if column.is_some() { "    " } else { "  " };
    let width = &self.schedule.width;
    for op in ops {
      let line = match op {
        Op::Alloc { slot } => {
          let buf = &self.schedule.buffers[*slot];
          format!("{}: {}", buf.name, buf.ty())
        }
        Op::Parallel { index, body } => {
          writeln!(out, "{pad}parallel {index} in {width} {{").unwrap();
          self.body(out, body, Some(index));
          "}".into()
        }
        Op::Call { call, id } => {
          let text = call.listing("");
          if let Some(id) = id {
            format!("%{id}: f32 = {text}")
          } else {
            text
          }
        }
        Op::Load { id, from } => format!("%{id}: f32 = load {}", self.address(from, column)),
        Op::Store { to, value } => format!("store %{value} -> {}", self.address(to, column)),
        Op::Bind { id, name, value } => format!("%{id}: f32 = bind {name}, %{value}"),
        Op::Scalar { id, slot } => format!("%{id}: f32 = scalar {}", self.scalars[*slot]),
        Op::Index { id, index } => {
          let name = match index {
            Index::Rows => &self.schedule.grid,
            Index::Width => width,
            Index::Row => &self.schedule.row,
            Index::Column => column.expect("column inside a parallel loop"),
          };
          format!("%{id}: f32 = index {name}")
        }
        Op::Literal { id, value } => format!("%{id}: f32 = const {value:?}"),
        Op::Unary { id, method, input } => format!("%{id}: f32 = {method} %{input}"),
        Op::Binary {
          id,
          method,
          lhs,
          rhs,
        } => format!("%{id}: f32 = {method} %{lhs}, %{rhs}"),
      };
      writeln!(out, "{pad}{line}").unwrap();
    }
  }
}
