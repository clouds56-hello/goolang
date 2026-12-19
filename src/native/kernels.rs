//! Emit a scalar operation once per arithmetic precision, then specialize
//! the surrounding contiguous load/store loop for each storage format.
//! Both CPU and device entry points use the same checked IR.
mod grad;
mod sum;

use super::*;
use goo_runtime::{Operation, Scalar};

const FORMATS: [(&str, &str); 4] = [
  ("f16", "_Float16"),
  ("bf16", "unsigned short"),
  ("f32", "float"),
  ("f64", "double"),
];

pub fn check_ptx(program: &Program) -> Result<(), String> {
  if program.functions.iter().any(|f| f.public && f.kernel) {
    Ok(())
  } else {
    Err("CUDA compilation requires at least one exported `#[kernel]` function".into())
  }
}

pub fn emit_ptx(program: &Program) -> Result<Vec<u8>, String> {
  check_ptx(program)?;
  let work = tempfile::tempdir().map_err(|e| e.to_string())?;
  let input = work.path().join("kernels.cu");
  let mut source = String::new();
  generate(&mut source, program, true);
  fs::write(&input, source).map_err(|e| e.to_string())?;
  let clang = env::var_os("GOO_CLANG").unwrap_or_else(|| "clang".into());
  let output = Command::new(&clang)
    .args([
      "-std=c++17",
      "-O3",
      "-ffp-contract=off",
      "-x",
      "cuda",
      "--cuda-device-only",
      "-nocudainc",
      "-nocudalib",
      "--cuda-gpu-arch=sm_80",
      "-S",
    ])
    .arg(input)
    .args(["-o", "-"])
    .output()
    .map_err(|e| {
      format!("cannot launch Clang {clang:?} for CUDA compilation: {e}. Set GOO_CLANG.")
    })?;
  if !output.status.success() {
    return Err(format!(
      "CUDA compilation requires Clang with the LLVM NVPTX backend ({}):\n{}",
      output.status,
      String::from_utf8_lossy(&output.stderr)
    ));
  }
  if !output.stdout.windows(6).any(|s| s == b".entry") {
    return Err("Clang did not produce a PTX entry point".into());
  }
  Ok(output.stdout)
}

fn expression(op: &Op, real: &str) -> String {
  use Operation::*;
  match op {
    Op::Scalar(Scalar::Float(bits)) => format!("({real})kernel_literal({bits}ull)"),
    Op::Copy(a) => format!("r[{a}]"),
    Op::Bool(b) => u8::from(*b).to_string(),
    Op::Unit => "0".into(),
    Op::Unary(_, a) => format!("!r[{a}]"),
    Op::Call(id, args) => {
      let values = args
        .iter()
        .map(|arg| format!("r[{arg}]"))
        .collect::<Vec<_>>();
      format!("lane_{id}_{real}({})", values.join(", "))
    }
    Op::Apply(p, a, b) => {
      let op = match p.op {
        Neg => return format!("-r[{a}]"),
        Abs if real == "float" => return format!("__builtin_fabsf(r[{a}])"),
        Abs => return format!("__builtin_fabs(r[{a}])"),
        Add => "+",
        Sub => "-",
        Mul => "*",
        Eq => "==",
        Ne => "!=",
        Lt => "<",
        Le => "<=",
        Gt => ">",
        Ge => ">=",
        _ => unreachable!("checked floating operation"),
      };
      format!("r[{a}] {op} r[{}]", b.unwrap())
    }
    _ => unreachable!("checked kernel expression"),
  }
}

fn block(out: &mut String, insts: &[Inst], real: &str, depth: usize) {
  let indent = "  ".repeat(depth);
  for inst in insts {
    match inst {
      Inst::Set(r, op) => writeln!(out, "{indent}r[{r}] = {};", expression(op, real)).unwrap(),
      Inst::Return(r) => writeln!(out, "{indent}return r[{r}];").unwrap(),
      Inst::If(test, yes, no) => {
        writeln!(out, "{indent}if (r[{test}]) {{").unwrap();
        block(out, yes, real, depth + 1);
        if !no.is_empty() {
          writeln!(out, "{indent}}} else {{").unwrap();
          block(out, no, real, depth + 1);
        }
        writeln!(out, "{indent}}}").unwrap();
      }
      _ => unreachable!("checked kernel instruction"),
    }
  }
}

fn name(f: &Function, format: &str) -> String {
  let op = if f.kernel_options.sum {
    "sum"
  } else {
    "kernel"
  };
  format!("goo_{op}_{}_{format}", emit::symbol(&f.name))
}

pub(super) fn bindings(out: &mut String, id: usize, f: &Function) {
  writeln!(out, "static const Kernel kernels_{id}[] = {{").unwrap();
  for (format, _) in FORMATS {
    let symbol = name(f, format);
    let derivative = if f.kernel_options.grad {
      let vjp = vjp_name(f, format);
      format!(", .backward = {vjp}, .backward_name = \"{vjp}\"")
    } else {
      String::new()
    };
    let host = if f.kernel_options.sum { "sum" } else { "cpu" };
    writeln!(
      out,
      "  {{ .{host} = {symbol}, .device_name = \"{symbol}\"{derivative} }},"
    )
    .unwrap();
  }
  out.push_str("};\n");
  if f.kernel_options.grad {
    for phase in ["forward", "backward"] {
      writeln!(
        out,
        "static PyObject *{phase}_{id}(PyObject *module, PyObject *args) {{
  return tensor_{phase}(args, {}, kernels_{id});
}}
static PyObject *wrap_{phase}_{id}(PyObject *module, PyObject *args) {{
  return guard(module, args, {phase}_{id});
}}
static PyMethodDef method_{phase}_{id} = {{ \"{phase}\", wrap_{phase}_{id}, METH_VARARGS, NULL }};",
        f.params.len()
      )
      .unwrap();
    }
  }
}

pub(super) fn dispatch(out: &mut String, id: usize, f: &Function) {
  if f.kernel_options.grad {
    let symbol = emit::symbol(&f.name);
    writeln!(
      out,
      "  if (tensor_arguments(args)) return tensor_apply(module, args, kernels_{id},
    \"{symbol}\", &method_forward_{id}, &method_backward_{id});"
    )
    .unwrap();
  } else {
    writeln!(
      out,
      "  if (tensor_arguments(args)) return tensor_call(args, kernels_{id}, NULL);"
    )
    .unwrap();
  }
}

pub(super) fn generate(out: &mut String, program: &Program, device: bool) {
  let kernels = program
    .functions
    .iter()
    .enumerate()
    .filter(|(_, f)| f.kernel);
  if !kernels.clone().any(|(_, f)| f.public) {
    return;
  }
  out.push_str(include_str!("kernels/values.h"));
  if device
    && kernels
      .clone()
      .any(|(_, f)| f.public && f.kernel_options.sum)
  {
    out.push_str(include_str!("kernels/shuffle.h"));
  }
  for real in ["float", "double"] {
    let mut bodies = String::new();
    for (id, f) in kernels.clone() {
      let params = (0..f.params.len())
        .map(|i| format!("{real} p{i}"))
        .collect::<Vec<_>>();
      let signature = format!("LANE {real} lane_{id}_{real}({})", params.join(", "));
      writeln!(out, "{signature};").unwrap();
      writeln!(bodies, "{signature} {{\n  {real} r[{}];", f.locals).unwrap();
      for i in 0..f.params.len() {
        writeln!(bodies, "  r[{}] = p{i};", i + 1).unwrap();
      }
      block(&mut bodies, &f.body, real, 1);
      bodies.push_str("  __builtin_unreachable();\n}\n");
    }
    out.push_str(&bodies);
    grad::emit(out, program, real);
  }
  for (id, f) in kernels.filter(|(_, f)| f.public) {
    for (format, ty) in FORMATS {
      let format = Storage { format, ty };
      if f.kernel_options.sum {
        sum::entry(out, id, f, format, device);
      } else {
        entry(out, id, f, format, device, false);
      }
      if f.kernel_options.grad {
        entry(out, id, f, format, device, true);
      }
    }
  }
}

fn vjp_name(f: &Function, format: &str) -> String {
  format!("goo_vjp_{}_{format}", emit::symbol(&f.name))
}

#[derive(Clone, Copy)]
struct Storage {
  format: &'static str,
  ty: &'static str,
}

impl Storage {
  fn real(self) -> &'static str {
    if self.format == "f64" {
      "double"
    } else {
      "float"
    }
  }

  fn load(self, expr: &str) -> String {
    match self.format {
      "bf16" => format!("load_bf16({expr})"),
      _ => format!("({}){expr}", self.real()),
    }
  }

  fn store(self, expr: &str) -> String {
    match self.format {
      "bf16" => format!("store_bf16({expr})"),
      _ => format!("({}){expr}", self.ty),
    }
  }

  fn device_inputs(self, out: &mut String, count: usize, backward: bool) {
    let ty = self.ty;
    for i in 0..count {
      if backward {
        write!(out, ", {ty} *__restrict__ g{i}").unwrap();
      }
      write!(out, ", const {ty} *a{i}, double s{i}").unwrap();
    }
  }

  fn host_inputs(self, out: &mut String, count: usize, backward: bool) {
    let ty = self.ty;
    let real = self.real();
    for i in 0..count {
      if backward {
        writeln!(out, "  {ty} *restrict g{i} = gradients[{i}];").unwrap();
      }
      writeln!(
        out,
        "  const {ty} *a{i} = inputs[{i}];\n  {real} s{i} = a{i} ? 0 : ({real})scalars[{i}];"
      )
      .unwrap();
    }
  }

  fn arguments(self, out: &mut String, count: usize, pad: &str) -> String {
    let real = self.real();
    let mut args = Vec::new();
    for i in 0..count {
      let read = self.load(&format!("a{i}[i]"));
      writeln!(out, "{pad}{real} x{i} = a{i} ? {read} : ({real})s{i};").unwrap();
      args.push(format!("x{i}"));
    }
    args.join(", ")
  }
}

fn entry(
  out: &mut String,
  id: usize,
  f: &Function,
  storage: Storage,
  device: bool,
  backward: bool,
) {
  let Storage { format, ty } = storage;
  let name = if backward {
    vjp_name(f, format)
  } else {
    name(f, format)
  };
  let real = storage.real();
  let seed_ty = if f.kernel_options.sum { real } else { ty };
  let count = f.params.len();
  if device {
    write!(
      out,
      "extern \"C\" __attribute__((global)) void {name}(unsigned long long n"
    )
    .unwrap();
    if backward {
      write!(out, ", const {seed_ty} *upstream, unsigned long long group").unwrap();
    } else {
      // Elementwise calls can replace one of their inputs. Each lane reads
      // all of its operands before writing the same index.
      write!(out, ", {ty} *dst").unwrap();
    }
    storage.device_inputs(out, count, backward);
    out.push_str(") {\n  unsigned long long i = (unsigned long long)__nvvm_read_ptx_sreg_ctaid_x() * __nvvm_read_ptx_sreg_ntid_x() + __nvvm_read_ptx_sreg_tid_x();\n  if (i < n) {\n");
  } else {
    let result = if backward {
      "const void *seed, uint64_t group, void *const *gradients"
    } else {
      "void *output"
    };
    writeln!(out, "void {name}(uint64_t n, {result}, const void *const *inputs, const double *scalars) {{\n  if (!n) return;").unwrap();
    if backward {
      writeln!(out, "  const {seed_ty} *upstream = seed;").unwrap();
    } else {
      writeln!(out, "  {ty} *dst = output;").unwrap();
    }
    storage.host_inputs(out, count, backward);
    out.push_str("  for (uint64_t i = 0; i < n; i++) {\n");
  }
  let args = storage.arguments(out, count, "    ");
  if backward {
    let index = "upstream[group == 1 ? i : (group ? i / group : 0)]";
    let upstream = if f.kernel_options.sum {
      index.into()
    } else {
      storage.load(index)
    };
    writeln!(
      out,
      "    {real} args[] = {{{args}}}, gradients_out[{count}];"
    )
    .unwrap();
    writeln!(
      out,
      "    reverse_{id}_{real}(args, {upstream}, gradients_out);"
    )
    .unwrap();
    for i in 0..count {
      let write = storage.store(&format!("gradients_out[{i}]"));
      writeln!(out, "    if (g{i}) g{i}[i] = {write};").unwrap();
    }
  } else {
    let value = storage.store(&format!("lane_{id}_{real}({args})"));
    writeln!(out, "    dst[i] = {value};").unwrap();
  }
  out.push_str("  }\n}\n");
}
