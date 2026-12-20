// Alternate training policies in fresh processes. Time only updates.
import { mkdtempSync, rmSync } from "node:fs";
import { cpus, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";

const { values } = parseArgs({ args: Bun.argv.slice(2), options: {
  "micro-batches": { type: "boolean", default: false },
  embeddings: { type: "boolean", default: false },
  recompute: { type: "boolean", default: false },
  attention: { type: "boolean", default: false },
} });
const split = values["micro-batches"];
const embeddings = values.embeddings;
const recompute = values.recompute;
const attention = values.attention;
if ([split, embeddings, recompute, attention].filter(Boolean).length > 1) {
  throw new Error("Choose one of --micro-batches, --embeddings, --recompute or --attention");
}
const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const python = process.env.GOO_PYTHON || "python3";
const device = process.env.GOO_DEVICE ?? "cpu";
const precision = process.env.GOO_PRECISION ?? "fp32";
const vocab = Number(process.env.GOO_VOCAB_SIZE ?? (recompute || attention ? "256" : "32768"));
const rounds = Number(process.env.GOO_ROUNDS ?? "3");
const context = Number(process.env.GOO_CONTEXT ?? (attention ? "512" : recompute ? "128" : split ? "64" : "16"));
const batch = Number(process.env.GOO_BATCH_SIZE ?? (attention ? "2" : recompute ? "8" : embeddings ? "4" : "16"));
const width = Number(process.env.GOO_WIDTH ?? (attention ? "64" : recompute ? "128" : embeddings ? "256" : "32"));
const layers = Number(process.env.GOO_LAYERS ?? (attention ? "4" : recompute ? "6" : "1"));
const limit = split ? Number(process.env.GOO_MICRO_BATCH_SIZE ?? "4") : batch;
const selected = process.env.GOO_LOSS_LAYOUT ?? "flat";
const steps = Number(process.env.GOO_STEPS ?? (attention ? "4" : recompute ? "8" : vocab <= 1024 ? "256" : "12"));

function check(value: number, key: string, min = 1, max = 2147483647) {
  if (!Number.isInteger(value) || value < min || value > max) {
    throw new Error(`${key} must be an integer in [${min}, ${max}]`);
  }
}
check(steps, "GOO_STEPS");
check(rounds, "GOO_ROUNDS");
check(vocab, "GOO_VOCAB_SIZE", 2, 262144);
check(batch, "GOO_BATCH_SIZE", split ? 2 : 1, 4096);
check(width, "GOO_WIDTH", 4, 32768);
check(layers, "GOO_LAYERS", 1, 256);
if (width % 4 !== 0) throw new Error("GOO_WIDTH must be divisible by four");
check(context, "GOO_CONTEXT", 1, 8192);
if (split) {
  check(limit, "GOO_MICRO_BATCH_SIZE", 1, batch - 1);
}
if (split || embeddings || recompute || attention) {
  if (!["sequence", "flat"].includes(selected)) throw new Error("Set GOO_LOSS_LAYOUT to sequence or flat");
}
if (!["fp32", "bf16"].includes(precision)) throw new Error("Set GOO_PRECISION to fp32 or bf16");
if (!/^(cpu|cuda(:\d+)?)$/.test(device)) throw new Error("Expected a CPU or CUDA device");

const base = { layout: selected, rows: batch, tied: false, checkpointed: false, mode: "masked" };

function run(command: string[], { layout, rows, tied, checkpointed, mode } = base) {
  const result = Bun.spawnSync(command, {
    cwd: root,
    env: {
      ...process.env, GOO_DEVICE: device, GOO_PRECISION: precision,
      GOO_ATTENTION: mode, GOO_LOSS_LAYOUT: layout, GOO_PROFILE: "0", GOO_STEPS: String(steps),
      GOO_VOCAB_SIZE: String(vocab), GOO_BATCH_SIZE: String(batch),
      GOO_CONTEXT: String(context), GOO_MICRO_BATCH_SIZE: String(rows), GOO_WIDTH: String(width),
      GOO_LAYERS: String(layers), GOO_ACTIVATION_CHECKPOINTING: checkpointed ? "1" : "0",
      GOO_TIE_EMBEDDINGS: tied ? "1" : "0", GOO_PROFILE_STORAGE: embeddings ? "1" : "0",
    },
    stderr: "inherit",
  });
  if (!result.success) throw new Error(command.join(" ") + "\n" + result.stdout.toString());
  return result;
}

function measure(command: string[], variant: typeof base) {
  const { layout, rows, checkpointed, mode } = variant;
  const result = run(command, variant);
  const output = result.stdout.toString().trim();
  const [hardware, model, ...lines] = output.split("\n");
  if (mode === "sdpa" && lines.shift() !== "attention sdpa") throw new Error(output);
  if (checkpointed && lines.shift() !== "recompute " + layers) throw new Error(output);
  if (rows < batch && lines.shift() !== "microbatch " + rows) throw new Error(output);
  const parameters = Number(model?.split(" ")[1]);
  if (embeddings) {
    const expected = [parameters * 4, parameters * 4, parameters * 8];
    if (lines.shift() !== "storage " + expected.join(" ")) throw new Error(output);
  }
  const [data, extra] = lines;
  const [label, resultLayout, dtype, size, count, time, rate, peak, loss, leftover] = (data ?? "").split(" ");
  if (!hardware.startsWith("device ") || !model?.includes(" " + batch + " rows " + context + " context ") || extra !== undefined ||
    label !== "result" || resultLayout !== layout || dtype !== precision || +size !== vocab || +count !== steps ||
    leftover !== undefined || !result.resourceUsage || !Number.isFinite(+loss) ||
    !(+time > 0 && +rate > 0 && +peak >= 0) || (device !== "cpu" && +peak === 0) ||
    Math.abs(+time * +rate - steps * batch * context) > 1e-4) {
    throw new Error("Unexpected measurement\n" + output);
  }
  return {
    hardware, model, parameters, seconds: +time, rate: +rate, loss: +loss,
    rss: result.resourceUsage.maxRSS / 2 ** 20, allocated: +peak / 2 ** 20,
  };
}

function median(values: number[]) {
  const sorted = values.toSorted((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  return (sorted[middle] + sorted[sorted.length - middle - 1]) / 2;
}

function variants() {
  if (attention) {
    return ["masked", "sdpa"].map(mode => ({ ...base, mode, name: mode }));
  }
  if (recompute) {
    return [false, true].map(checkpointed => ({ ...base, checkpointed, name: checkpointed ? "recompute" : "retain" }));
  }
  if (embeddings) {
    return [false, true].map(tied => ({ ...base, tied, name: tied ? "tied" : "separate" }));
  }
  if (split) {
    return [batch, limit].map(rows => ({ ...base, rows, name: selected + " rows per forward " + rows }));
  }
  return ["sequence", "flat"].map(layout => ({ ...base, layout, name: layout }));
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
    for (const variant of variants()) {
      cases.push({ target, ...variant, command, samples: [] as ReturnType<typeof measure>[] });
    }
  }
  console.log(device, precision, "vocabulary", vocab, "steps", steps, "processes per case", rounds);
  if (device === "cpu") console.log(cpus()[0]?.model, "1 PyTorch thread");
  if (recompute || attention) console.log("comparing", layers, "layers, width", width, selected, "layout");
  const finalLoss = new Map<string, number>();
  let configuration = "";
  let parameters = 0;
  for (let i = 0; i < rounds; i++) {
    for (const entry of i % 2 ? [...cases].reverse() : cases) {
      const sample = measure(entry.command, entry);
      if ((recompute || attention) && device === "cpu") {
        // Different attention backends can round differently. Both
        // Goo hosts should reproduce each policy's own CPU result.
        const reference = finalLoss.get(entry.mode);
        if (reference !== undefined && sample.loss !== reference) throw new Error("Final CPU loss changed");
        finalLoss.set(entry.mode, sample.loss);
      }
      const full = sample.parameters + (entry.tied ? vocab * width : 0);
      if (!parameters) parameters = full;
      if (full !== parameters) throw new Error("Unexpected parameter count: " + sample.model);
      const description = sample.hardware + "\n" + (embeddings
        ? selected + " width " + width + " rows " + batch + " context " + context
        : sample.model);
      if (!configuration) {
        configuration = description;
        console.log(configuration);
      }
      if (description !== configuration) throw new Error("Device or model changed across runs");
      entry.samples.push(sample);
      console.log(i + 1, entry.target, entry.name, sample.seconds.toFixed(6), "s,",
        sample.rate.toFixed(0), "tokens/s, final loss", sample.loss.toFixed(6));
    }
  }
  for (const { target, name, samples } of cases) {
    const seconds = median(samples.map(s => s.seconds));
    const rate = steps * batch * context / seconds;
    const rss = Math.max(...samples.map(s => s.rss));
    const allocated = Math.max(...samples.map(s => s.allocated));
    const rates = samples.map(s => s.rate);
    if (embeddings) {
      const count = samples[0].parameters;
      const mib = count * 4 / 2 ** 20;
      console.log(target, name, count, "parameters,", mib.toFixed(2), "MiB weights,",
        mib.toFixed(2), "MiB gradients,", (2 * mib).toFixed(2), "MiB AdamW moments");
    }
    console.log(target, name, "median", seconds.toFixed(6), "s,", rate.toFixed(0), "tokens/s,",
      "range", Math.min(...rates).toFixed(0) + "–" + Math.max(...rates).toFixed(0) + ",",
      rss.toFixed(1), "MiB peak RSS" + (device === "cpu" ? "" :
        `, ${allocated.toFixed(1)} MiB peak CUDA allocated`));
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
