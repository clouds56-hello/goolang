// Alternate layouts in fresh processes. The Goo workload times only updates.
import { mkdtempSync, rmSync } from "node:fs";
import { cpus, tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const python = process.env.GOO_PYTHON || "python3";
const device = process.env.GOO_DEVICE ?? "cpu";
const precision = process.env.GOO_PRECISION ?? "fp32";
const vocab = Number(process.env.GOO_VOCAB_SIZE ?? "32768");
const rounds = Number(process.env.GOO_ROUNDS ?? "3");
const steps = Number(process.env.GOO_STEPS ?? (vocab <= 1024 ? "256" : "12"));

function check(value: number, key: string, min = 1, max = 2147483647) {
  if (!Number.isInteger(value) || value < min || value > max) {
    throw new Error(`${key} must be an integer in [${min}, ${max}]`);
  }
}
check(steps, "GOO_STEPS");
check(rounds, "GOO_ROUNDS");
check(vocab, "GOO_VOCAB_SIZE", 2, 262144);
if (!["fp32", "bf16"].includes(precision)) throw new Error("Set GOO_PRECISION to fp32 or bf16");
if (!/^(cpu|cuda(:\d+)?)$/.test(device)) throw new Error("Expected a CPU or CUDA device");

function run(command: string[], layout = "sequence") {
  const result = Bun.spawnSync(command, {
    cwd: root,
    env: {
      ...process.env, GOO_DEVICE: device, GOO_PRECISION: precision,
      GOO_LOSS_LAYOUT: layout, GOO_PROFILE: "0", GOO_STEPS: String(steps),
      GOO_VOCAB_SIZE: String(vocab),
    },
    stderr: "inherit",
  });
  if (!result.success) throw new Error(command.join(" ") + "\n" + result.stdout.toString());
  return result;
}

function measure(command: string[], layout: string) {
  const result = run(command, layout);
  const output = result.stdout.toString().trim();
  const [hardware, model, data, extra] = output.split("\n");
  const [label, mode, dtype, size, count, time, rate, peak, loss, leftover] = (data ?? "").split(" ");
  if (!hardware.startsWith("device ") || !model?.startsWith("model ") || extra !== undefined ||
    label !== "result" || mode !== layout || dtype !== precision || +size !== vocab || +count !== steps ||
    leftover !== undefined || !result.resourceUsage || !Number.isFinite(+loss) ||
    !(+time > 0 && +rate > 0 && +peak >= 0) || (device !== "cpu" && +peak === 0) ||
    Math.abs(+time * +rate - steps * 16 * 16) > 1e-4) {
    throw new Error("Unexpected measurement\n" + output);
  }
  return {
    hardware, model, seconds: +time, rate: +rate, loss: +loss,
    rss: result.resourceUsage.maxRSS / 2 ** 20, allocated: +peak / 2 ** 20,
  };
}

function median(values: number[]) {
  const sorted = values.toSorted((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return (sorted[middle] + sorted[sorted.length - middle - 1]) / 2;
}

const dir = mkdtempSync(join(tmpdir(), "goo-loss-"));
try {
  const version = run([python, "-I", "-S", "--version"]).stdout.toString().match(/\d+\.\d+/)?.[0];
  if (!version) throw new Error("Expected a CPython version");
  const cases = [];
  for (const target of ["python", "native"]) {
    const path = join(dir, target === "python" ? "step_profile.pyc" : "step_profile");
    run([goo, "build", "workloads/step_profile", "-t", target, "--python-version", version, "-o", path]);
    const command = target === "python" ? [python, "-I", path] : [path];
    for (const layout of ["sequence", "flat"]) {
      cases.push({ target, layout, command, samples: [] as ReturnType<typeof measure>[] });
    }
  }
  console.log(device, precision, "vocabulary", vocab, "steps", steps, "processes per case", rounds);
  if (device === "cpu") console.log(cpus()[0]?.model, "1 PyTorch thread");
  let configuration = "";
  for (let i = 0; i < rounds; i++) {
    for (const entry of i % 2 ? [...cases].reverse() : cases) {
      const sample = measure(entry.command, entry.layout);
      const description = sample.hardware + "\n" + sample.model;
      if (!configuration) {
        configuration = description;
        console.log(configuration);
      }
      if (description !== configuration) throw new Error("Device or model changed across runs");
      entry.samples.push(sample);
      console.log(i + 1, entry.target, entry.layout, sample.seconds.toFixed(6), "s,",
        sample.rate.toFixed(0), "tokens/s, final loss", sample.loss.toFixed(6));
    }
  }
  for (const { target, layout, samples } of cases) {
    const seconds = median(samples.map(s => s.seconds));
    const rate = steps * 16 * 16 / seconds;
    const rss = Math.max(...samples.map(s => s.rss));
    const allocated = Math.max(...samples.map(s => s.allocated));
    console.log(target, layout, "median", seconds.toFixed(6), "s,", rate.toFixed(0), "tokens/s,",
      rss.toFixed(1), "MiB peak RSS" + (device === "cpu" ? "" :
        `, ${allocated.toFixed(1)} MiB peak CUDA allocated`));
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
