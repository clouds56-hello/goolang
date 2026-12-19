// Compare CPU tensor construction from one corpus of already encoded bytes.
// Measure peak RSS in a fresh process for each sample, including PyTorch.
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const python = process.env.GOO_PYTHON || "python3";
const mib = Number(process.env.GOO_MIB || "1");
const rounds = Number(process.env.GOO_ROUNDS || "3");
if (!Number.isInteger(mib) || mib < 1 || mib > 4 || !Number.isSafeInteger(rounds) || rounds < 1) {
  throw new Error("Set GOO_MIB to 1 through 4 and GOO_ROUNDS to a positive integer");
}

function run(args: string[], mode = "bytes") {
  const result = Bun.spawnSync(args, {
    cwd: root,
    env: { ...process.env, GOO_TOKENS: mode, GOO_MIB: String(mib) },
    stderr: "inherit",
  });
  if (!result.success) throw new Error(args.join(" ") + "\n" + result.stdout.toString());
  return result;
}

const dir = mkdtempSync(join(tmpdir(), "goo-tokens-"));
try {
  const version = run([python, "-I", "-S", "--version"]).stdout.toString().match(/\d+\.\d+/)?.[0];
  if (!version) throw new Error("Expected a CPython version");
  const records = [];
  for (const target of ["python", "native"]) {
    const file = join(dir, target === "python" ? "tokens.pyc" : "tokens");
    run([goo, "build", "workloads/token_windows", "-t", target, "--python-version", version, "-o", file]);
    const command = target === "python" ? [python, "-P", file] : [file];
    for (const mode of ["list", "bytes"]) {
      records.push({ target, command, mode, times: [] as number[], peak: 0 });
    }
  }
  for (let i = 0; i < rounds; i++) {
    for (const result of i % 2 === 0 ? records : [...records].reverse()) {
      const sample = run(result.command, result.mode);
      const output = sample.stdout.toString().trim();
      const [mode, size, elapsed, extra] = output.split(/\s+/);
      const seconds = Number(elapsed);
      if (mode !== result.mode || Number(size) !== mib * 2 ** 20 || extra !== undefined ||
        !(seconds > 0) || !Number.isFinite(seconds) || !sample.resourceUsage) {
        throw new Error("Unexpected measurement " + output);
      }
      result.times.push(seconds);
      result.peak = Math.max(result.peak, sample.resourceUsage.maxRSS);
    }
  }
  console.log(mib, "MiB input,", rounds, "processes per configuration, CPU");
  for (const { target, mode, times, peak } of records) {
    times.sort((a, b) => a - b);
    const middle = Math.floor(times.length / 2);
    const median = (times[middle] + times[times.length - 1 - middle]) / 2;
    console.log(target, mode, (1000 * median).toFixed(3), "ms median,",
      (mib / median).toFixed(1), "MiB/s,", (peak / 2 ** 20).toFixed(1), "MiB peak RSS");
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
