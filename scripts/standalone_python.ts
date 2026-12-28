// Run one Python program against the two local extension entry points.
// Use a new import directory for each process. Never modify site-packages.
import { existsSync, mkdtempSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const library = resolve(import.meta.dir, "../packages/standalone/target/release/libgoo_science_python.so");
if (!existsSync(library)) {
  console.error("Build the Python adapter with");
  console.error("PYO3_BUILD_EXTENSION_MODULE=1 cargo build --locked --release --manifest-path packages/standalone/Cargo.toml -p goo_science_python");
  process.exit(1);
}

const modules = mkdtempSync(join(tmpdir(), "goo_science_"));
try {
  for (const name of ["numpy", "polars"]) {
    symlinkSync(library, join(modules, name + ".so"));
  }
  const python = process.env.GOO_PYTHON || "python3";
  const result = Bun.spawnSync([python, "-S", "-P", ...Bun.argv.slice(2)], {
    env: { ...process.env, PYTHONPATH: modules },
    stdin: "inherit",
    stdout: "inherit",
    stderr: "inherit",
  });
  process.exitCode = result.exitCode ?? 1;
} finally {
  rmSync(modules, { recursive: true, force: true });
}
