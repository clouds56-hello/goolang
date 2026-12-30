//! Compile only the bundled inspection driver. User code, including the
//! package entry point, must never execute during backend inspection.
use super::{Binary, Input, Target, launch};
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
  /// Show the selected Goo operations as JSON. Works without Python or TileLang.
  Plan,
  /// List the symbolic device instructions in execution order.
  Schedule,
  /// Build a real TileLang PrimFunc and print its TIR.
  Tir,
  /// Lower the PrimFunc to backend source without launching a kernel.
  Source,
}

#[derive(Args)]
pub(super) struct Inspect {
  #[command(flatten)]
  input: Input,
  /// Kernel name or exact plan key from a call in this package.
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
  /// Number of rows in a last-axis kernel. Defaults to 1.
  #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
  rows: Option<u32>,
  /// Last dimension of a last-axis kernel. Defaults to 1024.
  #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
  width: Option<u32>,
  /// Set a named physical dimension, for example --dim m=65 --dim n=128.
  #[arg(long, value_name = "NAME=SIZE")]
  dim: Vec<String>,
  /// Choose a tile size with --const BM=64 or inspect automatic choices with --const BM=_.
  #[arg(long = "const", value_name = "NAME=SIZE")]
  constants: Vec<String>,
  /// Specialize a boolean kernel parameter to true. Other flags default to false.
  #[arg(long, value_name = "NAME")]
  flag: Vec<String>,
  #[arg(long, default_value = "float32", value_parser = ["float32", "float16", "bfloat16"])]
  dtype: String,
}

impl Inspect {
  pub(super) fn show(self, version: python::Version) -> Result<(), String> {
    let (_, program) = self.input.check()?;
    let kernels = &program.tiles;
    let kernel = if let Some(key) = &self.kernel
      && let Some(plan) = program.tile_specializations.get(key)
    {
      if !self.constants.is_empty() {
        return Err("use --const with the kernel name instead of a specialized plan key".into());
      }
      plan
    } else if let Some(name) = &self.kernel {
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
        .chain(program.tile_specializations.keys())
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
      return Err(format!("select a kernel with --kernel from {names}"));
    };
    let selection = kernel.select_with_constants(self.framework, self.device, &self.constants)?;
    let mut plan = selection.plan(self.rows, self.width, &self.dim, &self.flag)?;
    plan["dtype"] = self.dtype.into();
    if matches!(self.emit, Emit::Schedule) {
      println!("{}", selection.listing());
      return Ok(());
    }
    if matches!(self.emit, Emit::Plan) {
      println!("{}", serde_json::to_string_pretty(&plan).unwrap());
      return Ok(());
    }
    plan["source"] = matches!(self.emit, Emit::Source).into();
    let helper = Package::single(format!(
      "{}\n{}",
      goolang::tilelang::RUNTIME_SOURCE,
      include_str!("tilelang/inspect.goo"),
    ));
    let driver = helper.check().map_err(|e| helper.render(&e))?;
    let binary = Binary::python(python::bundle_for(&driver, version)?)?;
    let mut data = tempfile::tempfile().map_err(|e| e.to_string())?;
    data
      .write_all(plan.to_string().as_bytes())
      .and_then(|_| data.rewind())
      .map_err(|e| e.to_string())?;
    let status = launch(
      &binary,
      Target::Python,
      &driver,
      version,
      None,
      &[],
      |cmd| cmd.stdin(Stdio::from(data.try_clone()?)).status(),
    )?;
    if !status.success() {
      return Err(format!("TileLang inspection failed ({status})"));
    }
    Ok(())
  }
}
