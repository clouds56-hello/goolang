//! Compile only the bundled inspection driver. User code, including the
//! package entry point, must never execute during backend inspection.
use super::{Input, Target, launch, temporary};
use clap::{Args, ValueEnum};
use goolang::{
  Package, python,
  tilelang::{Device, Framework},
};
use std::{
  io::{Seek, Write},
  process::Stdio,
};

#[derive(Clone, Copy, ValueEnum)]
enum Emit {
  /// Show the selected Goo operations. Works without Python or TileLang.
  Plan,
  /// Build a real TileLang PrimFunc and print its TIR.
  Tir,
  /// Lower the PrimFunc to backend source without launching a kernel.
  Source,
}

#[derive(Args)]
pub(super) struct Inspect {
  #[command(flatten)]
  input: Input,
  /// Name to inspect when the package has more than one kernel.
  #[arg(long)]
  kernel: Option<String>,
  /// Execution framework for this preview.
  #[arg(long, default_value = "cuda", value_parser = Framework::parse)]
  framework: Framework,
  /// Preview an exact GPU model, for example b200.
  #[arg(long, value_parser = Device::parse)]
  device: Option<Device>,
  #[arg(long, value_enum, default_value_t = Emit::Plan)]
  emit: Emit,
  /// Number of rows in the sample tensor.
  #[arg(long, default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
  rows: u32,
  /// Last dimension of the sample tensor.
  #[arg(long, default_value_t = 1024, value_parser = clap::value_parser!(u32).range(1..))]
  width: u32,
  #[arg(long, default_value = "float32", value_parser = ["float32", "float16", "bfloat16"])]
  dtype: String,
}

impl Inspect {
  pub(super) fn show(self, version: python::Version) -> Result<(), String> {
    let (_, program) = self.input.check()?;
    let kernels = &program.tiles;
    let kernel = if let Some(name) = &self.kernel {
      kernels
        .get(name)
        .ok_or_else(|| format!("unknown tile kernel `{name}`"))?
    } else if kernels.len() == 1 {
      kernels.values().next().unwrap()
    } else if kernels.is_empty() {
      return Err("no tile kernels found. Declare a `#[kernel(tile)]` function.".into());
    } else {
      let names = kernels
        .keys()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
      return Err(format!("select a kernel with --kernel from {names}"));
    };
    if u64::from(self.rows) * u64::from(self.width) > i32::MAX as u64 {
      return Err("tile input exceeds the 32-bit index range".into());
    }
    let mut plan = kernel.select(self.framework, self.device)?;
    plan["rows"] = self.rows.into();
    plan["width"] = self.width.into();
    plan["dtype"] = self.dtype.into();
    if matches!(self.emit, Emit::Plan) {
      println!("{}", serde_json::to_string_pretty(&plan).unwrap());
      return Ok(());
    }
    plan["source"] = matches!(self.emit, Emit::Source).into();
    let helper = Package::single(concat!(
      include_str!("tilelang/runtime.goo"),
      "\n",
      include_str!("tilelang/inspect.goo"),
    ));
    let driver = helper.check().map_err(|e| helper.render(&e))?;
    let path = temporary(Target::Python, python::emit_for(&driver, version)?)?;
    let mut data = tempfile::tempfile().map_err(|e| e.to_string())?;
    data
      .write_all(plan.to_string().as_bytes())
      .and_then(|_| data.rewind())
      .map_err(|e| e.to_string())?;
    let status = launch(&path, Target::Python, &driver, version, None, &[], |cmd| {
      cmd.stdin(Stdio::from(data.try_clone()?)).status()
    })?;
    if !status.success() {
      return Err(format!("TileLang inspection failed ({status})"));
    }
    Ok(())
  }
}
