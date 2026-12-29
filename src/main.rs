mod tile;
mod wheel;

use clap::{Args, Parser, Subcommand, ValueEnum};
use goolang::{Package, ir::Program, native, package::valid_package_name, python, wasm};
use std::{
  env, fs,
  io::{self, Read, Write},
  path::{Path, PathBuf},
  process::{Command, ExitCode},
};

#[derive(Parser)]
#[command(
  name = "goo",
  about = "Compile Goo packages to CPython bytecode, WebAssembly or native code",
  version
)]
struct Cli {
  /// CPython version for bytecode and wheels (3.12, 3.13, 3.14).
  #[arg(long, global = true, default_value = "3.14", value_name = "VERSION")]
  python_version: python::Version,
  #[command(subcommand)]
  command: Action,
}

#[derive(Subcommand)]
enum Action {
  /// Create a package in a new directory.
  New {
    directory: PathBuf,
    /// Create a library with a public function instead of main.
    #[arg(long)]
    lib: bool,
  },
  /// Check the entire package for the selected target without emitting files.
  Check {
    #[command(flatten)]
    input: Input,
    /// Check compatibility with the selected output target.
    #[arg(long, short, value_enum, default_value_t)]
    target: BuildTarget,
  },
  /// Emit CPython bytecode by default. Use -t both to also emit WebAssembly.
  Build {
    #[command(flatten)]
    input: Input,
    #[arg(long, short, value_enum, default_value_t)]
    target: BuildTarget,
    /// Write files under this directory.
    #[arg(long, conflicts_with = "output")]
    out_dir: Option<PathBuf>,
    /// Set the main output path. A mixed module also writes companion libraries alongside it.
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Embed NVIDIA kernels in a Python extension.
    #[arg(long)]
    cuda: bool,
  },
  /// Package a compiled module as an installable Python wheel.
  Wheel(wheel::Options),
  /// Compile and run the package's main function on CPython by default.
  Run {
    #[command(flatten)]
    input: Input,
    #[arg(long, short, value_enum, default_value_t)]
    target: Target,
    /// Arguments for the program, following --.
    #[arg(last = true, value_name = "ARG")]
    args: Vec<String>,
  },
  /// Run tests on CPython by default. Use -t both to compare with WebAssembly.
  Test {
    #[command(flatten)]
    input: Input,
    #[arg(long, short, value_enum, default_value_t)]
    target: BuildTarget,
    /// Only run tests whose names contain this text.
    #[arg(long)]
    filter: Option<String>,
    /// List the selected tests without starting a runtime.
    #[arg(long)]
    list: bool,
  },
  /// Show the checked source tree with expression types and resolved calls.
  Hir(Input),
  /// Show typed SSA values, basic blocks and control flow.
  Mir {
    #[command(flatten)]
    input: Input,
    /// Emit the graph as JSON.
    #[arg(long)]
    json: bool,
  },
  /// Show the checked program as JSON, before target-specific emission.
  Ir(Input),
  /// Inspect a tile kernel's target selection, TileLang IR or backend source.
  Tile(tile::Inspect),
}

#[derive(Args)]
struct Input {
  /// Package directory, Goo.toml, member file, or standalone .goo source.
  #[arg(default_value = ".")]
  path: PathBuf,
}

#[derive(Clone, Copy, Default, ValueEnum)]
enum BuildTarget {
  Both,
  Extension,
  Ptx,
  /// Generate Python type declarations for the exported API.
  Pyi,
  Native,
  Wasm,
  #[default]
  #[value(alias = "pyc")]
  Python,
}

#[derive(Clone, Copy, Default, ValueEnum)]
enum Target {
  Wasm,
  Native,
  #[default]
  #[value(alias = "pyc")]
  Python,
}

impl BuildTarget {
  fn targets(self) -> Result<&'static [Target], String> {
    Ok(match self {
      Self::Pyi => return Err("Python stubs are declarations. Use `goo build -t pyi` and run tests with a program target.".into()),
      Self::Ptx => return Err("PTX is device code. Use `goo build -t ptx` and run tests with a program target.".into()),
      Self::Extension => return Err("a Python extension is loaded with `import`. Use `goo build -t extension` and run tests with a program target.".into()),
      Self::Both => &[Target::Wasm, Target::Python],
      Self::Native => &[Target::Native],
      Self::Wasm => &[Target::Wasm],
      Self::Python => &[Target::Python],
    })
  }

  fn check(self, program: &Program) -> Result<(), String> {
    match self {
      Self::Pyi => python::emit_stub(program).map(drop),
      Self::Ptx => native::check_ptx(program),
      Self::Extension => native::check_extension(program),
      Self::Native => native::check_target(program),
      Self::Both => wasm::check_target(program).and_then(|()| python::check_target(program)),
      Self::Wasm => wasm::check_target(program),
      Self::Python => python::check_target(program),
    }
  }
}

impl Target {
  fn name(self) -> &'static str {
    match self {
      Self::Wasm => "wasm",
      Self::Python => "python",
      Self::Native => "native",
    }
  }

  fn extension(self) -> &'static str {
    match self {
      Self::Wasm => "wasm",
      Self::Python => "pyc",
      Self::Native => "native",
    }
  }
}

impl Input {
  fn check(&self) -> Result<(Package, Program), String> {
    let package = Package::load(&self.path)?;
    let program = package.check().map_err(|e| package.render(&e))?;
    Ok((package, program))
  }
}

fn new_package(dir: &Path, lib: bool) -> Result<(), String> {
  let name = dir.file_name().and_then(|s| s.to_str()).filter(|s| valid_package_name(s))
    .ok_or("choose a package name starting with a letter or underscore, followed by letters, digits, hyphens or underscores")?;
  let create = || -> io::Result<()> {
    if let Some(parent) = dir.parent() {
      fs::create_dir_all(parent)?;
    }
    fs::create_dir(dir)?;
    fs::create_dir(dir.join("src"))?;
    fs::write(
      dir.join("Goo.toml"),
      format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n"),
    )?;
    fs::write(dir.join(".gitignore"), "/build/\n")?;
    if lib {
      fs::write(
        dir.join("src/lib.goo"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n\n#[test]\nfn adds_two_numbers() {\n  assert(add(20, 22) == 42);\n}\n",
      )?;
    } else {
      fs::write(
        dir.join("src/main.goo"),
        "fn main() {\n  println(\"Hello, Goolang!\");\n}\n",
      )?;
    }
    Ok(())
  };
  create().map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
  println!("created {name} in {}", dir.display());
  Ok(())
}

fn build(
  pkg: &Package,
  program: &Program,
  target: BuildTarget,
  version: python::Version,
  dir: Option<PathBuf>,
  output: Option<PathBuf>,
  cuda: bool,
) -> Result<(), String> {
  let dir = dir.unwrap_or_else(|| pkg.root.join("build"));
  if cuda && !matches!(target, BuildTarget::Extension) {
    return Err("use --cuda with --target extension to embed GPU kernels".into());
  }
  if matches!(target, BuildTarget::Pyi) {
    let name = pkg.name.replace('-', "_");
    let path = output.unwrap_or_else(|| dir.join(format!("{name}.pyi")));
    validate_stub_output(&path)?;
    return install(vec![(
      path,
      python::emit_stub(program)?.into_bytes(),
      false,
    )]);
  }
  if matches!(target, BuildTarget::Ptx) {
    let path = output.unwrap_or_else(|| dir.join(format!("{}.ptx", pkg.name)));
    validate_output(&path)?;
    return install(vec![(path, native::emit_ptx(program)?, false)]);
  }
  if matches!(target, BuildTarget::Extension) {
    let name = pkg.name.replace('-', "_");
    let path = output.unwrap_or_else(|| dir.join(format!("{name}.so")));
    validate_output(&path)?;
    let module = path
      .file_name()
      .and_then(|s| s.to_str())
      .and_then(|s| s.split('.').next())
      .unwrap_or_default();
    let bytes = if cuda {
      native::emit_cuda_extension(program, module)?
    } else {
      native::emit_extension(program, module)?
    };
    return install(vec![(path, bytes, false)]);
  }
  let targets = target.targets()?;
  if targets.len() > 1 && output.is_some() {
    return Err("use -o for a single target or --out-dir with --target both".into());
  }
  let mut pending = Vec::new();
  for target in targets {
    let path = output.clone().unwrap_or_else(|| match target {
      Target::Native if program.entry.is_none() => dir.join(format!("lib{}.so", pkg.name)),
      Target::Native => dir.join(&pkg.name),
      _ => dir.join(format!("{}.{}", pkg.name, target.extension())),
    });
    validate_output(&path)?;
    let bytes = match target {
      Target::Wasm => wasm::emit(program)?,
      Target::Native => native::emit(program)?,
      Target::Python => {
        let bundle = python::bundle_for(program, version)?;
        for (suffix, bytes) in bundle.companions {
          pending.push((companion_path(&path, suffix), bytes, false));
        }
        bundle.bytecode
      }
    };
    pending.push((
      path,
      bytes,
      matches!(target, Target::Native) && program.entry.is_some(),
    ));
  }
  install(pending)
}

fn companion_path(module: &Path, suffix: &str) -> PathBuf {
  let mut path = module.as_os_str().to_owned();
  path.push(suffix);
  path.into()
}

fn validate_output(path: &Path) -> Result<(), String> {
  if path.extension().is_some_and(|s| s == "goo")
    || path.file_name().is_some_and(|s| s == "Goo.toml")
  {
    return Err(format!(
      "refusing to overwrite Goolang input {}",
      path.display()
    ));
  }
  Ok(())
}

// A project's own stubs may share a directory with generated files.
// Inspect only the header and never follow a link to a different file.
fn validate_stub_output(path: &Path) -> Result<(), String> {
  validate_output(path)?;
  let failed = |e| format!("cannot inspect {}: {e}", path.display());
  let metadata = match fs::symlink_metadata(path) {
    Ok(metadata) => metadata,
    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
    Err(e) => return Err(failed(e)),
  };
  if metadata.is_file() && metadata.len() >= python::STUB_HEADER.len() as u64 {
    let mut header = [0; python::STUB_HEADER.len()];
    fs::File::open(path)
      .and_then(|mut file| file.read_exact(&mut header))
      .map_err(failed)?;
    if header == python::STUB_HEADER.as_bytes() {
      return Ok(());
    }
  }
  Err(format!(
    "refusing to replace {} without the generated stub header. Use -o to choose another path.",
    path.display()
  ))
}

// Generate every artifact before replacing any previous successful build.
fn install(pending: Vec<(PathBuf, Vec<u8>, bool)>) -> Result<(), String> {
  let mut staged = Vec::new();
  for (path, bytes, executable) in pending {
    let write = || -> io::Result<_> {
      let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
      fs::create_dir_all(parent)?;
      if path.is_dir() {
        return Err(io::Error::other("output is a directory"));
      }
      let mut temp = tempfile::NamedTempFile::new_in(parent)?;
      temp.write_all(&bytes)?;
      temp.flush()?;
      if executable {
        #[cfg(unix)]
        {
          use std::os::unix::fs::PermissionsExt;
          temp
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o700))?;
        }
      }
      Ok(temp)
    };
    let file = write().map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    staged.push((path, file));
  }
  for (path, file) in staged {
    file
      .persist(&path)
      .map_err(|e| format!("cannot install {}: {e}", path.display()))?;
    println!("built {}", path.display());
  }
  Ok(())
}

fn launch<T>(
  binary: &Binary,
  target: Target,
  program: &Program,
  version: python::Version,
  test: Option<&str>,
  args: &[String],
  execute: impl Fn(&mut Command) -> io::Result<T>,
) -> Result<T, String> {
  let (path, needs_site) = match binary {
    Binary::File(file) => (file.to_path_buf(), false),
    Binary::Python { dir, needs_site } => (dir.path().join("main.pyc"), *needs_site),
  };
  match target {
    Target::Native => execute(Command::new(path).args(test).args(args))
      .map_err(|e| format!("cannot launch native program: {e}")),
    Target::Python => execute(
      Command::new(version.interpreter())
        .args(if program.python_imports.is_some() || needs_site {
          &["-P"][..]
        } else {
          &["-I", "-S"][..]
        })
        .arg(path)
        .args(test)
        .args(args),
    )
    .map_err(|e| format!("cannot launch CPython: {e}")),
    Target::Wasm => {
      let run = |js: &std::ffi::OsStr| {
        execute(
          Command::new(js)
            .args(["-e", include_str!("wasm/run.js")])
            .arg(&path)
            .arg(test.unwrap_or("_start"))
            .args(args),
        )
      };
      if let Some(js) = env::var_os("GOO_JS") {
        run(&js)
      } else {
        match run("bun".as_ref()) {
          Err(e) if e.kind() == io::ErrorKind::NotFound => run("node".as_ref()),
          result => result,
        }
      }
      .map_err(|e| format!("cannot launch Bun or Node: {e}. Set GOO_JS to a JavaScript runtime."))
    }
  }
}

fn run(
  program: &Program,
  target: Target,
  version: python::Version,
  args: &[String],
) -> Result<(), String> {
  if program.entry.is_none() {
    return Err("this package has no main function. Use `goo build` to compile a library.".into());
  }
  let binary = match target {
    Target::Native => Binary::File(native::compile(program)?),
    Target::Wasm => Binary::wasm(wasm::emit(program)?)?,
    Target::Python => Binary::python(python::bundle_for(program, version)?)?,
  };
  let status = launch(
    &binary,
    target,
    program,
    version,
    None,
    args,
    Command::status,
  )?;
  if !status.success() {
    return Err(format!("program failed ({status})"));
  }
  Ok(())
}

enum Binary {
  File(tempfile::TempPath),
  Python {
    dir: tempfile::TempDir,
    needs_site: bool,
  },
}

impl Binary {
  fn wasm(bytes: Vec<u8>) -> Result<Self, String> {
    let file = tempfile::Builder::new()
      .suffix(".wasm")
      .tempfile()
      .map_err(|e| e.to_string())?
      .into_temp_path();
    fs::write(&file, bytes).map_err(|e| e.to_string())?;
    Ok(Self::File(file))
  }

  fn python(bundle: python::Bundle) -> Result<Self, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let module = dir.path().join("main.pyc");
    fs::write(&module, bundle.bytecode).map_err(|e| e.to_string())?;
    for (suffix, bytes) in bundle.companions {
      fs::write(companion_path(&module, suffix), bytes).map_err(|e| e.to_string())?;
    }
    Ok(Self::Python {
      dir,
      needs_site: !bundle.requirements.is_empty(),
    })
  }
}

fn test(
  input: Input,
  target: BuildTarget,
  version: python::Version,
  filter: Option<String>,
  list: bool,
) -> Result<(), String> {
  let targets = target.targets()?;
  let package = Package::load(input.path)?;
  let suite = package
    .test_suite(filter.as_deref().unwrap_or_default())
    .map_err(|e| package.render(&e))?;
  match target {
    BuildTarget::Native => native::check_tests(&suite.program)?,
    _ => target.check(&suite.program)?,
  }
  let count = suite.names().count();
  if count == 0
    && let Some(filter) = filter
  {
    return Err(format!("no tests matched {filter:?}"));
  }
  if list {
    for name in suite.names() {
      println!("{name}");
    }
    return Ok(());
  }
  let mut binaries = Vec::new();
  if count != 0 {
    for &target in targets {
      let binary = match target {
        Target::Wasm => Binary::wasm(wasm::emit(&suite.program)?)?,
        Target::Python => Binary::python(python::bundle_tests(&suite, version)?)?,
        Target::Native => Binary::File(native::compile_tests(&suite)?),
      };
      binaries.push((binary, target));
    }
  }
  let mut failed = 0;
  for name in suite.names() {
    let mut ok = true;
    let mut stdout: Option<Vec<u8>> = None;
    for (binary, target) in &binaries {
      let output = launch(
        binary,
        *target,
        &suite.program,
        version,
        Some(name),
        &[],
        Command::output,
      )?;
      if !output.status.success() {
        ok = false;
        eprintln!(
          "{name} [{}] failed ({})\n{}{}",
          target.name(),
          output.status,
          String::from_utf8_lossy(&output.stdout),
          String::from_utf8_lossy(&output.stderr)
        );
      } else if let Some(previous) = &stdout {
        if previous != &output.stdout {
          ok = false;
          eprintln!(
            "{name} produced different output\nwasm   {:?}\npython {:?}",
            String::from_utf8_lossy(previous),
            String::from_utf8_lossy(&output.stdout)
          );
        }
      } else {
        stdout = Some(output.stdout);
      }
    }
    if !ok {
      failed += 1;
    }
    println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
  }
  println!("{} passed, {failed} failed", count - failed);
  if failed != 0 {
    return Err(format!("test failures in {}", package.name));
  }
  Ok(())
}

fn execute(cli: Cli) -> Result<(), String> {
  match cli.command {
    Action::New { directory, lib } => new_package(&directory, lib),
    Action::Tile(options) => options.show(cli.python_version),
    Action::Check { input, target } => {
      let (pkg, program) = input.check()?;
      target.check(&program)?;
      let count = pkg.sources.len();
      let suffix = if count == 1 { "" } else { "s" };
      let dependencies = match pkg.dependency_count() {
        0 => String::new(),
        1 => ", 1 dependency".to_owned(),
        n => format!(", {n} dependencies"),
      };
      println!(
        "checked {} ({count} source file{suffix}{dependencies})",
        pkg.name
      );
      Ok(())
    }
    Action::Build {
      input,
      target,
      out_dir,
      output,
      cuda,
    } => {
      let (pkg, program) = input.check()?;
      build(
        &pkg,
        &program,
        target,
        cli.python_version,
        out_dir,
        output,
        cuda,
      )
    }
    Action::Wheel(options) => options.build(cli.python_version),
    Action::Run {
      input,
      target,
      args,
    } => run(&input.check()?.1, target, cli.python_version, &args),
    Action::Test {
      input,
      target,
      filter,
      list,
    } => test(input, target, cli.python_version, filter, list),
    Action::Hir(input) => {
      let package = Package::load(&input.path)?;
      let (_, hir) = package.check_with_hir().map_err(|e| package.render(&e))?;
      serde_json::to_writer_pretty(io::stdout().lock(), &hir).map_err(|e| e.to_string())?;
      println!();
      Ok(())
    }
    Action::Mir { input, json } => {
      let package = Package::load(&input.path)?;
      let (_, _, mir) = package.check_with_mir().map_err(|e| package.render(&e))?;
      let mut output = io::stdout().lock();
      if json {
        serde_json::to_writer_pretty(&mut output, &mir).map_err(|e| e.to_string())?;
        writeln!(output).map_err(|e| e.to_string())
      } else {
        write!(output, "{mir}").or_else(|e| match e.kind() {
          io::ErrorKind::BrokenPipe => Ok(()),
          _ => Err(e.to_string()),
        })
      }
    }
    Action::Ir(input) => {
      let (_, program) = input.check()?;
      serde_json::to_writer_pretty(io::stdout().lock(), &program).map_err(|e| e.to_string())?;
      println!();
      Ok(())
    }
  }
}

fn main() -> ExitCode {
  match execute(Cli::parse()) {
    Ok(()) => ExitCode::SUCCESS,
    Err(message) => {
      if message.starts_with("error:") {
        eprintln!("{message}");
      } else {
        eprintln!("error: {message}");
      }
      ExitCode::FAILURE
    }
  }
}
