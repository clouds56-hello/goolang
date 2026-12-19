//! Reverse-mode differentiation of a checked, loop-free scalar kernel.
//! Linked registers can be reused or overwritten. Save only operands
//! needed by a derivative and the decisions that select a reverse path.
//! All storage is local to one element, with constant indexes so LLVM
//! can promote these arrays to registers.
use super::*;

#[derive(Default)]
struct Reverse {
  saved: usize,
  returns: usize,
  forward: String,
}

impl Reverse {
  fn save(&mut self, reg: Reg, pad: &str) -> usize {
    let slot = self.saved;
    self.saved += 1;
    writeln!(self.forward, "{pad}keep[{slot}] = r[{reg}];").unwrap();
    slot
  }

  fn assignment(&mut self, dest: Reg, op: &Op, real: &str, pad: &str) -> String {
    use Operation::*;
    // Read the destination's adjoint before clearing it. The previous
    // value of the same register must start with a fresh adjoint.
    let mut code = String::new();
    let body = match op {
      Op::Copy(x) => format!("d[{x}] += v;"),
      Op::Apply(p, x, y) => match p.op {
        Neg => format!("d[{x}] -= v;"),
        Abs => {
          let a = self.save(*x, pad);
          format!("d[{x}] += keep[{a}] > 0 ? v : (keep[{a}] < 0 ? -v : 0);")
        }
        Add => format!("d[{x}] += v; d[{}] += v;", y.unwrap()),
        Sub => format!("d[{x}] += v; d[{}] -= v;", y.unwrap()),
        Mul => {
          let y = y.unwrap();
          let a = self.save(*x, pad);
          let b = self.save(y, pad);
          format!("if (v != 0) {{ d[{x}] += v * keep[{b}]; d[{y}] += v * keep[{a}]; }}")
        }
        Eq | Ne | Lt | Le | Gt | Ge => String::new(),
        _ => unreachable!("checked kernel operation"),
      },
      Op::Call(id, args) => {
        let start = self.saved;
        let mut code =
          format!("if (v != 0) {{\n{pad}  reverse_{id}_{real}(keep + {start}, v, parts);\n");
        for (i, arg) in args.iter().enumerate() {
          self.save(*arg, pad);
          writeln!(code, "{pad}  d[{arg}] += parts[{i}];").unwrap();
        }
        format!("{code}{pad}}}")
      }
      Op::Bool(_) | Op::Unit | Op::Unary(..) | Op::Scalar(_) => String::new(),
      _ => unreachable!("checked kernel expression"),
    };
    writeln!(self.forward, "{pad}r[{dest}] = {};", expression(op, real)).unwrap();
    if !body.is_empty() {
      writeln!(code, "{pad}v = d[{dest}];").unwrap();
    }
    writeln!(code, "{pad}d[{dest}] = 0;").unwrap();
    if !body.is_empty() {
      writeln!(code, "{pad}{body}").unwrap();
    }
    code
  }

  fn block(&mut self, insts: &[Inst], real: &str, depth: usize) -> String {
    let pad = "  ".repeat(depth);
    let mut reverse = Vec::new();
    for inst in insts {
      let stmt = match inst {
        Inst::Set(dest, op) => self.assignment(*dest, op, real, &pad),
        Inst::If(test, yes, no) => {
          let flag = self.save(*test, &pad);
          writeln!(self.forward, "{pad}if (r[{test}]) {{").unwrap();
          let mut code = format!(
            "{pad}if (keep[{flag}]) {{\n{}",
            self.block(yes, real, depth + 1)
          );
          if !no.is_empty() {
            writeln!(self.forward, "{pad}}} else {{").unwrap();
            writeln!(code, "{pad}}} else {{").unwrap();
            code.push_str(&self.block(no, real, depth + 1));
          }
          writeln!(self.forward, "{pad}}}").unwrap();
          format!("{code}{pad}}}\n")
        }
        Inst::Return(r) => {
          // Start at the matching reverse instruction. An early return
          // must never replay a later branch or read an unsaved operand.
          let label = self.returns;
          self.returns += 1;
          writeln!(self.forward, "{pad}d[{r}] = seed; goto back_{label};").unwrap();
          format!("{pad}back_{label}: ;\n")
        }
        _ => unreachable!("checked kernel instruction"),
      };
      reverse.push(stmt);
    }
    reverse.into_iter().rev().collect()
  }
}

pub(super) fn emit(out: &mut String, program: &Program, real: &str) {
  // A plain kernel can contribute to a differentiable caller without
  // exposing its own backward entry point. Follow those dependencies.
  fn callees(code: &[Inst], todo: &mut Vec<usize>) {
    for inst in code {
      match inst {
        Inst::Set(_, Op::Call(id, _)) => todo.push(*id),
        Inst::If(_, yes, no) => {
          callees(yes, todo);
          callees(no, todo);
        }
        _ => (),
      }
    }
  }
  let mut todo = program
    .functions
    .iter()
    .enumerate()
    .filter_map(|(id, f)| (f.public && f.kernel_options.grad).then_some(id))
    .collect::<Vec<_>>();
  let mut emitted = vec![false; program.functions.len()];
  let mut bodies = String::new();
  while let Some(id) = todo.pop() {
    if std::mem::replace(&mut emitted[id], true) {
      continue;
    }
    let f = &program.functions[id];
    callees(&f.body, &mut todo);
    let mut pass = Reverse::default();
    let reverse = pass.block(&f.body, real, 1);
    let signature =
      format!("LANE void reverse_{id}_{real}(const {real} *args, {real} seed, {real} *out)");
    writeln!(out, "{signature};").unwrap();
    writeln!(bodies, "{signature} {{").unwrap();
    writeln!(
      bodies,
      "  {real} r[{}], d[{}] = {{0}}, v, keep[{}], parts[16];",
      f.locals,
      f.locals,
      pass.saved.max(1)
    )
    .unwrap();
    for i in 0..f.params.len() {
      writeln!(bodies, "  r[{}] = args[{i}];", i + 1).unwrap();
    }
    bodies.push_str(&pass.forward);
    bodies.push_str("  __builtin_unreachable();\n");
    bodies.push_str(&reverse);
    for i in 0..f.params.len() {
      writeln!(bodies, "  out[{i}] = d[{}];", i + 1).unwrap();
    }
    bodies.push_str("}\n");
  }
  out.push_str(&bodies);
}
