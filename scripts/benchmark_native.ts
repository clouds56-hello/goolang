// Measure prebuilt programs. Include process startup and output in each
// sample. A run is only valid if every target prints the same weight.
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const python = process.env.GOO_PYTHON || "python3";
const wasmHost = readFileSync(join(root, "src/wasm/run.js"), "utf8");
const dir = mkdtempSync(join(tmpdir(), "goo-bench-"));

function run(args: string[]) {
  const result = Bun.spawnSync(args, { cwd: root });
  if (!result.success) throw new Error(result.stderr.toString() || args[0]);
  return result.stdout.toString().trim();
}

try {
  const version = run([python, "--version"]);
  const minor = version.match(/^Python (3\.1[234])\./)?.[1];
  if (!minor) throw new Error("Set GOO_PYTHON to CPython 3.12, 3.13 or 3.14");
  const commands = new Map([
    ["native", [join(dir, "fit")]],
    ["python", [python, "-I", "-S", join(dir, "fit.pyc")]],
    ["wasm", [process.execPath, "-e", wasmHost, join(dir, "fit.wasm")]],
  ]);
  const samples = new Map<string, number[]>();
  for (const [target, cmd] of commands) {
    run([goo, "build", "workloads/linear_fit.goo", "--python-version", minor, "-t", target, "-o", cmd.at(-1)!]);
    samples.set(target, []);
  }
  console.log(version, "| Bun", Bun.version, "|", run([process.env.GOO_CLANG || "clang", "--version"]).split("\n")[0]);
  let weight: string | undefined;
  for (let round = 0; round <= 5; round++) {
    for (const [target, cmd] of commands) {
      const start = performance.now();
      const result = run(cmd);
      const ms = performance.now() - start;
      weight ??= result;
      if (!weight || !Number.isFinite(Number(weight)) || result !== weight) {
        throw new Error(`${target} got ${result}, expected ${weight}`);
      }
      if (round > 0) samples.get(target)!.push(ms);
    }
  }
  console.log("1,000,000 updates, final weight", weight);
  for (const [target, times] of samples) {
    times.sort((a, b) => a - b);
    console.log(`${target} median ${times[2].toFixed(2)} ms (${times.map(t => t.toFixed(2)).join(", ")})`);
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
