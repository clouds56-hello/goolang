use clap::{Args, Parser, Subcommand, ValueEnum};
use goolang::{Package, ir::Program, package::valid_package_name, python, wasm};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, ExitCode, ExitStatus},
};

#[derive(Parser)]
#[command(
    name = "goo",
    about = "Compile Goolang packages to WebAssembly and CPython bytecode",
    version
)]
struct Cli {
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
    /// Parse and type-check the entire package without emitting files.
    Check(Input),
    /// Emit .wasm and .pyc files into the package's build directory by default.
    Build {
        #[command(flatten)]
        input: Input,
        #[arg(long, short, value_enum, default_value_t = BuildTarget::Both)]
        target: BuildTarget,
        /// Write files under this directory.
        #[arg(long, conflicts_with = "output")]
        out_dir: Option<PathBuf>,
        /// Set the output path for a single target.
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Compile and execute the package's main function.
    Run {
        #[command(flatten)]
        input: Input,
        #[arg(long, short, value_enum, default_value_t = Target::Wasm)]
        target: Target,
    },
    /// Show the checked program as JSON, before target-specific emission.
    Ir(Input),
}

#[derive(Args)]
struct Input {
    /// Package directory, Goo.toml, member file, or standalone .goo source.
    #[arg(default_value = ".")]
    path: PathBuf,
}

#[derive(Clone, Copy, ValueEnum)]
enum BuildTarget {
    Both,
    Wasm,
    #[value(alias = "pyc")]
    Python,
}

#[derive(Clone, Copy, ValueEnum)]
enum Target {
    Wasm,
    #[value(alias = "pyc")]
    Python,
}

impl Target {
    fn extension(self) -> &'static str {
        match self {
            Self::Wasm => "wasm",
            Self::Python => "pyc",
        }
    }

    fn compile(self, program: &Program) -> Result<Vec<u8>, String> {
        match self {
            Self::Wasm => Ok(wasm::emit(program)),
            Self::Python => python::emit(program),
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
                "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
            )?;
        } else {
            fs::write(
                dir.join("src/main.goo"),
                "fn main() {\n    println(\"Hello, Goolang!\");\n}\n",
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
    dir: Option<PathBuf>,
    output: Option<PathBuf>,
) -> Result<(), String> {
    let targets: &[Target] = match target {
        BuildTarget::Both if output.is_some() => {
            return Err(
                "use -o with --target wasm or --target python, or use --out-dir for both".into(),
            );
        }
        BuildTarget::Both => &[Target::Wasm, Target::Python],
        BuildTarget::Wasm => &[Target::Wasm],
        BuildTarget::Python => &[Target::Python],
    };
    let dir = dir.unwrap_or_else(|| pkg.root.join("build"));
    let mut pending = Vec::new();
    for target in targets {
        let path = output
            .clone()
            .unwrap_or_else(|| dir.join(format!("{}.{}", pkg.name, target.extension())));
        if path.extension().is_some_and(|s| s == "goo")
            || path.file_name().is_some_and(|s| s == "Goo.toml")
        {
            return Err(format!(
                "refusing to overwrite Goolang input {}",
                path.display()
            ));
        }
        let bytes = target.compile(program)?;
        pending.push((path, bytes));
    }
    // Generate every artifact before replacing any previous successful build.
    let mut staged = Vec::new();
    for (path, bytes) in pending {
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
            Ok(temp)
        };
        let file = write().map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        staged.push((path, file));
    }
    for (path, file) in staged {
        file.persist(&path)
            .map_err(|e| format!("cannot install {}: {e}", path.display()))?;
        println!("built {}", path.display());
    }
    Ok(())
}

fn run_wasm(path: &Path) -> io::Result<ExitStatus> {
    let launch = |js: &std::ffi::OsStr| {
        Command::new(js)
            .args(["-e", include_str!("wasm/run.js")])
            .arg(path)
            .status()
    };
    if let Some(js) = env::var_os("GOO_JS") {
        return launch(&js);
    }
    match launch("bun".as_ref()) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => launch("node".as_ref()),
        result => result,
    }
}

fn run(program: &Program, target: Target) -> Result<(), String> {
    if program.entry.is_none() {
        return Err(
            "this package has no main function. Use `goo build` to compile a library.".into(),
        );
    }
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = dir.path().join(format!("program.{}", target.extension()));
    fs::write(&path, target.compile(program)?).map_err(|e| e.to_string())?;
    let status = match target {
        Target::Wasm => run_wasm(&path).map_err(|e| {
            format!("cannot launch Bun or Node: {e}. Set GOO_JS to a JavaScript runtime.")
        })?,
        Target::Python => Command::new(python::interpreter())
            .args(["-I", "-S"])
            .arg(&path)
            .status()
            .map_err(|e| format!("cannot launch CPython: {e}"))?,
    };
    if !status.success() {
        return Err(format!("program failed ({status})"));
    }
    Ok(())
}

fn execute(cli: Cli) -> Result<(), String> {
    match cli.command {
        Action::New { directory, lib } => new_package(&directory, lib),
        Action::Check(input) => {
            let (pkg, _) = input.check()?;
            println!("checked {} ({} source files)", pkg.name, pkg.sources.len());
            Ok(())
        }
        Action::Build {
            input,
            target,
            out_dir,
            output,
        } => {
            let (pkg, program) = input.check()?;
            build(&pkg, &program, target, out_dir, output)
        }
        Action::Run { input, target } => run(&input.check()?.1, target),
        Action::Ir(input) => {
            let (_, program) = input.check()?;
            serde_json::to_writer_pretty(io::stdout().lock(), &program)
                .map_err(|e| e.to_string())?;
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
