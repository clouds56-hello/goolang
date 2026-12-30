//! Symbolic tile extents, transfer origins and nested device expressions.
use super::*;
use std::fmt::{self, Display, Write};

impl AxisCount {
  fn count(&self) -> String {
    if self.step == 1 {
      self.axis.clone()
    } else {
      format!("ceildiv({}, {})", self.axis, self.step)
    }
  }
}

impl Display for Value {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match self {
      Self::Infinity => f.write_str("inf"),
      Self::Int { value } => value.fmt(f),
      Self::Float { value } => write!(f, "{value:?}"),
      Self::Bool { value } => value.fmt(f),
      Self::Var { name } => f.write_str(name),
      Self::Load { name, indices } => write!(f, "{name}[{}]", indices.join(", ")),
      Self::Unary { method, arg } => write!(f, "{method}({arg})"),
      Self::Binary { method, lhs, rhs } => write!(f, "{method}({lhs}, {rhs})"),
      Self::Select {
        index,
        test,
        yes,
        no,
      } => {
        let ty = if *index { "i32" } else { "f32" };
        write!(f, "select.{ty}({test}, {yes}, {no})")
      }
    }
  }
}

impl Schedule {
  pub(in crate::tilelang) fn listing(
    &self,
    out: &mut String,
    framework: Framework,
    layout: &Layout,
  ) {
    let axes = self
      .grid
      .iter()
      .map(|axis| {
        let name = &axis.partition.index;
        let count = axis.partition.count();
        if axis.reverse {
          format!("{name} in reverse({count})")
        } else {
          format!("{name} in {count}")
        }
      })
      .collect::<Vec<_>>()
      .join(", ");
    let threads = preview::threads(framework, self.threads);
    writeln!(out, "  grid {axes}{threads}").unwrap();
    for buf in &self.buffers {
      writeln!(out, "  {}: {}", buf.name, buf.ty()).unwrap();
    }
    for (name, tensor) in self.outputs.iter().zip(&layout.outputs) {
      if !tensor.permute.is_empty() {
        let mut order = vec![""; tensor.axes.len()];
        for (&pos, axis) in tensor.permute.iter().zip(&tensor.axes) {
          order[pos] = axis;
        }
        writeln!(out, "  store {name} in order [{}]", order.join(", ")).unwrap();
      }
    }
    body(out, &self.body, "  ");
    writeln!(out, "  return {}", self.outputs.join(", ")).unwrap();
  }
}

fn body(out: &mut String, ops: &[Op], pad: &str) {
  let nested = |out: &mut String, header: String, ops: &[Op]| {
    writeln!(out, "{pad}{header} {{").unwrap();
    body(out, ops, &format!("{pad}  "));
    writeln!(out, "{pad}}}").unwrap();
  };
  for op in ops {
    let text = match op {
      Op::Parallel {
        indices,
        shape,
        body,
      } => {
        nested(
          out,
          format!("parallel ({}) in ({})", indices.join(", "), extents(shape)),
          body,
        );
        continue;
      }
      Op::Serial { index, count, body } => {
        nested(out, format!("serial {index} in {count}"), body);
        continue;
      }
      Op::Pipelined {
        axis,
        start,
        end,
        stages,
        body,
      } => {
        let mut range = axis.count();
        if start.is_some() || end.is_some() {
          let lo = start
            .as_ref()
            .map_or_else(|| "0".into(), ToString::to_string);
          let hi = end
            .as_ref()
            .map_or_else(|| range.clone(), ToString::to_string);
          write!(range, " clip {lo}..{hi}").unwrap();
        }
        nested(
          out,
          format!("pipelined {} in {range} stages {stages}", axis.index),
          body,
        );
        continue;
      }
      Op::Bind { name, ty, value } => format!("{name}: {} = {value}", ty.name()),
      Op::Store { to, indices, value } => format!("store {value} -> {to}[{}]", indices.join(", ")),
      Op::Call { call, options } => {
        let option = match options {
          CallOptions::None {} | CallOptions::Product { transpose_b: false } => String::new(),
          CallOptions::Product { transpose_b: true } => ", transpose_b: true".into(),
          CallOptions::Axis { dim } => format!(", dim: {dim}"),
          CallOptions::Fill { value } => format!(", {value}"),
        };
        call.listing(&option)
      }
    };
    writeln!(out, "{pad}{text}").unwrap();
  }
}
