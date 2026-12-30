//! Restore the names behind row buffer slots. The numeric IDs are the
//! actual scalar values used by the checked schedule and the adapter.
use super::*;
use std::fmt::Write;

struct Names<'a> {
  schedule: &'a Schedule,
  layout: &'a Layout,
  inputs: Vec<&'a str>,
  scalars: Vec<&'a str>,
  scratch: Vec<&'a str>,
}

impl Schedule {
  pub(in crate::tilelang) fn listing(
    &self,
    out: &mut String,
    signature: &Signature,
    layout: &Layout,
    framework: Framework,
  ) {
    let parameters = |kind| {
      signature
        .parameters
        .iter()
        .filter_map(|(name, ty)| (*ty == kind).then_some(name.as_str()))
        .collect()
    };
    let mut names = Names {
      schedule: self,
      layout,
      inputs: parameters(Input::Tensor),
      scalars: parameters(Input::Float),
      scratch: vec![""; self.scratch_buffers],
    };
    let threads = preview::threads(framework, self.threads.unwrap_or(128));
    writeln!(out, "  grid {} in {}{threads}", self.row, self.grid).unwrap();
    names.body(out, &self.body, None);
    out.push_str("  return @output\n");
  }
}

impl<'a> Names<'a> {
  fn address(&self, buffer: Buffer, column: Option<&str>) -> String {
    let (name, shape) = match buffer {
      Buffer::Input(i) => (self.inputs[i], self.layout.inputs[i]),
      Buffer::Scratch(i) => {
        let name = self.scratch[i];
        return column.map_or_else(|| name.to_owned(), |j| format!("{name}[{j}]"));
      }
      Buffer::Output => ("@output", self.layout.output),
    };
    let row = &self.schedule.row;
    let col = column.unwrap_or("..");
    match shape {
      Shape::Matrix => format!("{name}[{row}, {col}]"),
      Shape::Vector => format!("{name}[{col}]"),
      Shape::Rows => format!("{name}[{row}]"),
    }
  }

  fn body(&mut self, out: &mut String, ops: &'a [Op], column: Option<&str>) {
    let pad = if column.is_some() { "    " } else { "  " };
    let width = &self.schedule.width;
    for op in ops {
      let line = match op {
        Op::AllocFragment { slot, name } | Op::AllocShared { slot, name } => {
          self.scratch[*slot] = name;
          let space = if matches!(op, Op::AllocShared { .. }) {
            "shared"
          } else {
            "fragment"
          };
          format!("{name} = alloc_{space} f32[{width}]")
        }
        Op::Parallel { index, body } => {
          writeln!(out, "{pad}parallel {index} in {width} {{").unwrap();
          self.body(out, body, Some(index));
          "}".into()
        }
        Op::Copy { from, to } => format!(
          "copy {} -> {}",
          self.address(*from, None),
          self.address(*to, None)
        ),
        Op::Reduce { id, method, from } => {
          format!("%{id} = reduce_{method} {}", self.address(*from, None))
        }
        Op::Load { id, from } => format!("%{id} = load {}", self.address(*from, column)),
        Op::Store { to, value } => format!("store %{value} -> {}", self.address(*to, column)),
        Op::Bind { id, name, value } => format!("%{id} = bind {name}, %{value}"),
        Op::Scalar { id, slot } => format!("%{id} = scalar {}", self.scalars[*slot]),
        Op::Index { id, index } => {
          let name = match index {
            Index::Rows => &self.schedule.grid,
            Index::Width => width,
            Index::Row => &self.schedule.row,
            Index::Column => column.expect("column inside a parallel loop"),
          };
          format!("%{id} = index {name}")
        }
        Op::Literal { id, value } => format!("%{id} = const {value:?}"),
        Op::Unary { id, method, input } => format!("%{id} = {method} %{input}"),
        Op::Binary {
          id,
          method,
          lhs,
          rhs,
        } => format!("%{id} = {method} %{lhs}, %{rhs}"),
      };
      writeln!(out, "{pad}{line}").unwrap();
    }
  }
}
