//! Single-module Python distributions (RFCs 0176, 0179 and 0315).
mod requirements;

use super::{Input, install};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use clap::{Args, ValueEnum};
use goolang::{native, python::Version};
use sha2::{Digest, Sha256};
use std::{
  env::consts::ARCH,
  io::{Cursor, Write},
  path::PathBuf,
};
use zip::{CompressionMethod, DateTime, ZipWriter, result::ZipResult, write::SimpleFileOptions};

#[derive(Args)]
pub(super) struct Options {
  #[command(flatten)]
  input: Input,
  /// Choose version-specific bytecode or a local native extension.
  #[arg(long, short, value_enum, default_value_t = Target::Python)]
  target: Target,
  /// Override the distribution and import name from Goo.toml.
  #[arg(long)]
  name: Option<String>,
  /// Add a Python requirement to those in Goo.toml, e.g. torch>=2.6. Repeat for more.
  #[arg(long, value_name = "REQUIREMENT")]
  requires: Vec<String>,
  /// Write the wheel here instead of the package's build directory.
  #[arg(long)]
  out_dir: Option<PathBuf>,
  /// Embed NVIDIA kernels in a native extension.
  #[arg(long)]
  cuda: bool,
}

#[derive(Clone, Copy, PartialEq, ValueEnum)]
enum Target {
  #[value(alias = "pyc")]
  Python,
  Extension,
}

impl Options {
  pub(super) fn build(self, version: Version) -> Result<(), String> {
    if self.cuda && self.target != Target::Extension {
      return Err("use --cuda with --target extension to embed GPU kernels".into());
    }
    let (pkg, program) = self.input.check()?;
    let name = self
      .name
      .as_deref()
      .or_else(|| pkg.python_name())
      .unwrap_or(&pkg.name);
    let module = import_name(name)?;
    let release = pkg
      .version
      .as_deref()
      .filter(|v| valid_release(v))
      .ok_or("a wheel needs a numeric [package] version in Goo.toml such as 0.1.0")?;
    let dist = format!("{}-{release}", normalized(name));
    let py = format!("cp3{}", version.minor());
    let mut files = Vec::new();
    let runtime = match self.target {
      Target::Python => {
        let bundle = goolang::python::distribution_for(&program, version)?;
        files.push((format!("{module}.pyc"), bundle.bytecode));
        for (suffix, bytes) in bundle.companions {
          files.push((format!("{module}.pyc{suffix}"), bytes));
        }
        bundle.requirements
      }
      Target::Extension => {
        files.push((
          format!("{module}.so"),
          native::emit_extension_for(&program, &module, version, self.cuda)?,
        ));
        Vec::new()
      }
    };
    if !runtime.is_empty() && normalized(name) == normalized(goo_wasm_host::DISTRIBUTION) {
      return Err("the wheel would depend on itself as its Wasm host. Use --name to choose a different distribution name.".into());
    }
    let dependencies = requirements::collect(&pkg, &self.requires, &runtime)?;
    let metadata = metadata(name, release, version, dependencies);
    let mixed = files.len() > 1;
    let pure = self.target == Target::Python && !mixed;
    let tag = if pure {
      format!("{py}-none-any")
    } else {
      if !matches!(ARCH, "x86_64" | "aarch64") {
        return Err(format!("no local Python wheel platform tag for {ARCH}"));
      }
      format!("{py}-{py}-linux_{ARCH}")
    };
    let build = if self.cuda {
      Some("1cuda")
    } else if mixed {
      Some("1mixed")
    } else {
      None
    };
    let directory = self.out_dir.unwrap_or_else(|| pkg.root.join("build"));
    let prefix = build.map_or_else(String::new, |b| format!("{b}-"));
    let path = directory.join(format!("{dist}-{prefix}{tag}.whl"));
    let mut wheel = format!(
      "Wheel-Version: 1.0\nGenerator: goo {}\nRoot-Is-Purelib: {}\nTag: {tag}\n",
      env!("CARGO_PKG_VERSION"),
      pure,
    );
    if let Some(build) = build {
      wheel.push_str(&format!("Build: {build}\n"));
    }
    let archive = archive(&dist, &files, &metadata, &wheel)
      .map_err(|err| format!("cannot create {}: {err}", path.display()))?;
    install(vec![(path, archive, false)])
  }
}

// Use the normalized distribution for filenames and dependency identity.
// An import name is case-sensitive and must keep repeated underscores.
fn normalized(name: &str) -> String {
  name
    .split(['-', '_', '.'])
    .filter(|part| !part.is_empty())
    .map(str::to_ascii_lowercase)
    .collect::<Vec<_>>()
    .join("_")
}

fn valid_distribution(name: &str) -> bool {
  name
    .as_bytes()
    .first()
    .is_some_and(u8::is_ascii_alphanumeric)
    && name
      .as_bytes()
      .last()
      .is_some_and(u8::is_ascii_alphanumeric)
    && name
      .bytes()
      .all(|ch| ch.is_ascii_alphanumeric() || b"-_.".contains(&ch))
}

fn import_name(name: &str) -> Result<String, String> {
  if !valid_distribution(name)
    || !name.as_bytes()[0].is_ascii_alphabetic()
    || name.contains('.')
    || goolang::python::is_keyword(name)
  {
    return Err(format!(
      "invalid wheel name {name:?}. Use --name with an ASCII letter first, a letter or digit last, and only letters, digits, hyphens or underscores. Avoid Python keywords."
    ));
  }
  Ok(name.replace('-', "_"))
}

fn valid_release(value: &str) -> bool {
  value.split('.').all(|part| {
    !part.is_empty()
      && (part == "0" || !part.starts_with('0'))
      && part.bytes().all(|ch| ch.is_ascii_digit())
  })
}

fn metadata<'a>(
  name: &str,
  release: &str,
  version: Version,
  dependencies: impl Iterator<Item = &'a str>,
) -> String {
  let mut result = format!(
    "Metadata-Version: 2.1\nName: {name}\nVersion: {release}\nRequires-Python: ==3.{}.*\n",
    version.minor(),
  );
  for requirement in dependencies {
    result.push_str(&format!("Requires-Dist: {requirement}\n"));
  }
  result
}

fn archive(
  dist: &str,
  files: &[(String, Vec<u8>)],
  metadata: &str,
  wheel: &str,
) -> ZipResult<Vec<u8>> {
  let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
  let options = SimpleFileOptions::default()
    .compression_method(CompressionMethod::Stored)
    // Store the same Unix permissions and creator ID on every build host.
    .system(zip::System::Unix)
    .unix_permissions(0o644)
    .last_modified_time(DateTime::default());
  let info = format!("{dist}.dist-info");
  let mut record = String::new();
  // Validated paths contain no commas, quotes or newlines in the RECORD CSV.
  let modules = files
    .iter()
    .map(|(path, bytes)| (path.clone(), bytes.as_slice()));
  for (path, data) in modules.chain([
    (format!("{info}/METADATA"), metadata.as_bytes()),
    (format!("{info}/WHEEL"), wheel.as_bytes()),
  ]) {
    zip.start_file(&path, options)?;
    zip.write_all(data)?;
    let digest = URL_SAFE_NO_PAD.encode(Sha256::digest(data));
    record.push_str(&format!("{path},sha256={digest},{}\n", data.len()));
  }
  let path = format!("{info}/RECORD");
  zip.start_file(&path, options)?;
  zip.write_all(record.as_bytes())?;
  writeln!(zip, "{path},,")?;
  Ok(zip.finish()?.into_inner())
}
