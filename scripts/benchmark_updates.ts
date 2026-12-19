// A fresh Python process owns the input, model and timing for one case.
// Each run compares the final parameters with an independent PyTorch update.
import { mkdtempSync, rmSync } from "node:fs";
import { cpus, tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const python = process.env.GOO_PYTHON || "python3";
const device = process.env.GOO_DEVICE ?? "cpu";
const precision = process.env.GOO_PRECISION ?? "fp32";
const [mode, input, extra] = Bun.argv.slice(2);
const weights = mode === "weights";
const size = Number(input ?? (weights ? 4194304 : 32768));
const steps = Number(process.env.GOO_STEPS ?? (weights ? 32 : 8));
const rounds = Number(process.env.GOO_ROUNDS ?? 3);

function check(value: number, key: string, min = 1, max = 2147483647) {
  if (!Number.isInteger(value) || value < min || value > max) {
    throw new Error(`${key} must be an integer in [${min}, ${max}]`);
  }
}

if (!["step", "weights"].includes(mode) || extra !== undefined) {
  throw new Error("Usage: bun scripts/benchmark_updates.ts weights [count] | step [vocabulary]");
}
check(size, weights ? "weight count" : "vocabulary", weights ? 1 : 2, weights ? 2147483647 : 262144);
check(steps, "GOO_STEPS");
check(rounds, "GOO_ROUNDS");
if (!/^(cpu|cuda(:\d+)?)$/.test(device)) throw new Error("Expected a CPU or CUDA device");
if (!["fp32", "bf16"].includes(precision) || (weights && precision === "bf16")) {
  throw new Error("Use fp32 for weights or fp32 or bf16 for a complete step");
}

function run(cmd: string[]) {
  const result = Bun.spawnSync(cmd, {
    cwd: root,
    env: {
      ...process.env, GOO_DEVICE: device, GOO_PRECISION: precision,
      OMP_NUM_THREADS: "1", MKL_NUM_THREADS: "1", OPENBLAS_NUM_THREADS: "1",
    },
    stderr: "inherit",
  });
  if (!result.success) throw new Error(cmd.join(" ") + "\n" + result.stdout.toString());
  return result.stdout.toString().trim();
}

const dir = mkdtempSync(join(tmpdir(), "goo-update-"));
const variants = ["torch_copy", "goo_copy", "torch_add", "goo_out"];
try {
  const version = run([python, "-I", "-S", "--version"]).match(/\d+\.\d+/)?.[0];
  if (!version) throw new Error("Expected a CPython version");
  run([goo, "build", "workloads/train_ops", "-t", "extension", "--out-dir", dir,
    ...(device === "cpu" ? [] : ["--cuda"])]);
  run([goo, "build", "workloads/byte_lm", "-t", "python", "--out-dir", dir,
    "--python-version", version]);
  console.log(mode, size, precision, steps, "timed updates per process,", rounds, "rounds");
  const rows = variants.map(variant => ({
    variant, times: [] as number[], cpuPeak: 0, gpuPeak: 0,
  }));
  let configuration = "";
  for (let i = 0; i < rounds; i++) {
    const offset = i % rows.length;
    for (const row of [...rows.slice(offset), ...rows.slice(0, offset)]) {
      const sample = JSON.parse(run([python, "-I", "tests/update_comparison.py", dir,
        mode, row.variant, String(size), String(steps)]));
      if (sample.variant !== row.variant || !(sample.seconds > 0 && sample.rss > 0) ||
        (device !== "cpu" && !(sample.gpu > 0))) throw new Error("Invalid measurement");
      const hardware = device === "cpu" ? cpus()[0]?.model : sample.device;
      const description = [hardware, "CPython", version, "PyTorch", sample.torch,
        "1 host thread,", sample.values, "reference tensors"].join(" ");
      if (!configuration) {
        configuration = description;
        console.log(configuration);
      }
      if (description !== configuration) throw new Error("Device or model changed");
      const time = sample.seconds * 1000 / steps;
      console.log(i + 1, row.variant, time.toFixed(5), "ms per update");
      row.times.push(time);
      row.cpuPeak = Math.max(row.cpuPeak, sample.rss);
      row.gpuPeak = Math.max(row.gpuPeak, sample.gpu);
    }
  }
  for (const { variant, times, cpuPeak, gpuPeak } of rows) {
    times.sort((a, b) => a - b);
    const mid = Math.floor(times.length / 2);
    const median = (times[mid] + times[times.length - mid - 1]) / 2;
    console.log(variant, "median", median.toFixed(5), "ms, range",
      times[0].toFixed(5), "to", times.at(-1)!.toFixed(5), "ms,",
      cpuPeak.toFixed(1), "MiB peak RSS" + (device === "cpu" ? "" :
        `, ${gpuPeak.toFixed(1)} MiB peak CUDA allocated`));
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
