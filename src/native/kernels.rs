//! Emit a scalar operation once per arithmetic precision, then specialize
//! the surrounding contiguous load/store loop for each storage format.
//! Both CPU and device entry points use the same checked IR.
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

pub(super) fn name(f: &Function, format: &str) -> String {
  format!("goo_kernel_{}_{format}", emit::symbol(&f.name))
}

pub(super) fn dispatch(out: &mut String, f: &Function) {
  out.push_str("  if (tensor_arguments(args)) {\n    static const Kernel kernels[] = {\n");
  for (format, _) in FORMATS {
    let symbol = name(f, format);
    writeln!(out, "      {{ {symbol}, \"{symbol}\" }},").unwrap();
  }
  out.push_str("    };\n    return tensor_call(args, kernels);\n  }\n");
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
  }
  for (id, f) in kernels.filter(|(_, f)| f.public) {
    for (format, ty) in FORMATS {
      entry(out, id, f, format, ty, device);
    }
  }
}

fn entry(out: &mut String, id: usize, f: &Function, format: &str, ty: &str, device: bool) {
  let name = name(f, format);
  let real = if format == "f64" { "double" } else { "float" };
  let count = f.params.len();
  if device {
    write!(out, "extern \"C\" __attribute__((global)) void {name}(unsigned long long n, {ty} *__restrict__ dst").unwrap();
    for i in 0..count {
      write!(out, ", const {ty} *a{i}, double s{i}").unwrap();
    }
    out.push_str(") {\n  unsigned long long i = (unsigned long long)__nvvm_read_ptx_sreg_ctaid_x() * __nvvm_read_ptx_sreg_ntid_x() + __nvvm_read_ptx_sreg_tid_x();\n  if (i < n) {\n");
  } else {
    writeln!(out, "void {name}(uint64_t n, void *restrict output, const void *const *inputs, const double *scalars) {{
  if (!n) return;
  {ty} *dst = output;").unwrap();
    for i in 0..count {
      writeln!(
        out,
        "  const {ty} *a{i} = inputs[{i}];\n  {real} s{i} = a{i} ? 0 : ({real})scalars[{i}];"
      )
      .unwrap();
    }
    out.push_str("  for (uint64_t i = 0; i < n; i++) {\n");
  }
  let mut args = Vec::new();
  for i in 0..count {
    let read = if format == "bf16" {
      format!("load_bf16(a{i}[i])")
    } else {
      format!("({real})a{i}[i]")
    };
    writeln!(out, "    {real} x{i} = a{i} ? {read} : ({real})s{i};").unwrap();
    args.push(format!("x{i}"));
  }
  let value = format!("lane_{id}_{real}({})", args.join(", "));
  let store = if format == "bf16" {
    format!("store_bf16({value})")
  } else {
    format!("({ty}){value}")
  };
  writeln!(out, "    dst[i] = {store};\n  }}\n}}").unwrap();
}
