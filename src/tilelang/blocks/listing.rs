//! Symbolic tile extents, transfer origins and nested device expressions.
use super::*;
use std::fmt::{self, Display, Write};

fn extents(shape: &[Extent]) -> String {
  shape
    .iter()
    .map(|extent| match extent {
      Extent::Fixed(n) => n.to_string(),
      Extent::Dim(name) => name.clone(),
    })
    .collect::<Vec<_>>()
    .join(", ")
}

impl AxisCount {
  fn count(&self) -> String {
    if self.step == 1 {
      self.axis.clone()
    } else {
      format!("ceildiv({}, {})", self.axis, self.step)
    }
  }
}

impl Display for Region {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str(&self.name)?;
    if !self.offsets.is_empty() {
      let offsets = self
        .offsets
        .iter()
        .map(|offset| match offset {
          None => "..".to_owned(),
          Some(axis) if axis.step == 1 => axis.index.clone(),
          Some(axis) => format!("{} * {}", axis.index, axis.step),
        })
        .collect::<Vec<_>>();
      write!(f, "[{}]", offsets.join(", "))?;
    }
    Ok(())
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
  pub(in crate::tilelang) fn listing(&self, out: &mut String, framework: Framework) {
    let axes = self
      .grid
      .iter()
      .map(|axis| format!("{} in {}", axis.index, axis.count()))
      .collect::<Vec<_>>()
      .join(", ");
    let threads = preview::threads(framework, self.threads);
    writeln!(out, "  grid {axes}{threads}").unwrap();
    for buffer in &self.scratch {
      let space = if buffer.shared { "shared" } else { "fragment" };
      let ty = if buffer.f32 { "f32" } else { "dtype" };
      writeln!(
        out,
        "  {} = alloc_{space} {ty}[{}]",
        buffer.name,
        extents(&buffer.shape)
      )
      .unwrap();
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
      Op::Bind { name, value } => format!("{name} = {value}"),
      Op::Store { to, indices, value } => format!("store {value} -> {to}[{}]", indices.join(", ")),
      Op::Clear { to } => format!("clear {to}"),
      Op::Fill { to, value } => format!("fill {to}, {value}"),
      Op::Copy { from, to } => format!("copy {from} -> {to}"),
      Op::Gemm {
        a,
        b,
        acc,
        transpose_b,
      } => {
        let b = if *transpose_b {
          format!("transpose({b})")
        } else {
          b.clone()
        };
        format!("gemm {a}, {b} -> {acc}")
      }
      Op::Reduce {
        method,
        from,
        to,
        dim,
      } => format!("reduce_{method} {from}, dim {dim} -> {to}"),
    };
    writeln!(out, "{pad}{text}").unwrap();
  }
}
