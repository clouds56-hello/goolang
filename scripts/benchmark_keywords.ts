// Build each host in isolation so an extension cannot shadow the bytecode.
import { mkdtempSync, rmSync } from "node:fs";
import { cpus, tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const baseline = process.env.GOO_BASELINE;
const interpreter = process.env.GOO_PYTHON || "python3";
const python = Bun.which(interpreter) ?? resolve(interpreter);

function run(cmd: string[], cwd = root) {
  const result = Bun.spawnSync(cmd, {
    cwd, stderr: "inherit", env: { ...process.env, GOO_PYTHON: python },
  });
  if (!result.success) throw new Error(cmd.join(" ") + "\n" + result.stdout.toString());
  return result.stdout.toString().trim();
}

const description = run([python, "-I", "-S", "--version"]);
const version = description.match(/\d+\.\d+/)?.[0];
if (!version) throw new Error("Expected a CPython version");
console.log(cpus()[0]?.model, description);
for (const host of ["python", "extension"]) {
  const dir = mkdtempSync(join(tmpdir(), "goo-keywords-"));
  try {
    const build = ["build", "tests/fixtures/keyword_batch.goo", "-t", host,
      "--python-version", version];
    run([goo, ...build, "--out-dir", dir]);
    if (baseline) {
      const suffix = host === "extension" ? "so" : "pyc";
      run([baseline, ...build, "-o", join(dir, `keyword_baseline.${suffix}`)]);
    }
    console.log(host);
    console.log(run([python, "-I", "-S", join(root, "tests/fixtures/keyword_batch.py"),
      "--measure", ...(baseline ? ["--baseline"] : [])], dir));
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}
