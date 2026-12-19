// Measure the training loop and peak process memory on Linux. Each sample
// starts a fresh process so allocator high-water marks are independent.
import { mkdtempSync, rmSync, truncateSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const python = process.env.GOO_PYTHON || "python3";
const dir = mkdtempSync(join(tmpdir(), "goo-stream-"));
const native = join(dir, "byte_lm");
const pyc = join(dir, "byte_lm.pyc");
const file = join(dir, "corpus.txt");
const context = 16;
const batch = 16;
const prefix = 256;
const text = "Fine rain falls on the fields. The mist clears.\n".repeat(1500);

function run(args: string[], env: Record<string, string> = {}) {
  const sample = Bun.spawnSync(args, {
    cwd: root,
    env: { ...process.env, ...env },
    stderr: "inherit",
  });
  if (!sample.success) throw new Error(args.join(" ") + "\n" + sample.stdout.toString());
  return sample;
}

function measure(host: string, command: string[], bytes: number, steps: number) {
  const sample = run(command, {
    GOO_DEVICE: "cpu",
    GOO_CUDA_GRAPH: "0",
    GOO_MODEL: "default",
    GOO_OPTIMIZER: "adamw",
    GOO_PRECISION: "fp32",
    GOO_SAMPLER: "stream",
    GOO_CHUNK_CHARS: "1024",
    GOO_STEPS: String(steps),
    GOO_TIMING: "1",
    GOO_CORPUS: file,
    GOO_CHECKPOINT: "",
  });
  const output = sample.stdout.toString().trim();
  const timing = /^training ([\d.]+) s  (\d+) tokens\/s$/m.exec(output);
  const examples = Math.min(steps * batch, bytes - context);
  if (!timing || !sample.resourceUsage ||
    Math.abs(+timing[1] * +timing[2] - examples * context) > +timing[1] + 1) {
    throw new Error("Expected a timing and peak RSS for the requested tokens\n" + output);
  }
  const mib = (sample.resourceUsage.maxRSS / 2 ** 20).toFixed(1);
  console.log(host, bytes, "bytes,", steps, "steps,", timing[2], "tokens/s,", mib, "MiB peak RSS");
  return output.replace(timing[0], "");
}

try {
  const version = run([python, "-I", "-S", "--version"]).stdout.toString().match(/\d+\.\d+/)?.[0];
  if (!version) throw new Error("Expected a CPython version");
  for (const [target, out] of [["python", pyc], ["native", native]]) {
    run([goo, "build", "workloads/byte_lm", "-t", target, "--python-version", version, "-o", out]);
  }
  let baseline = "";
  for (const bytes of [prefix * batch + context, 65551, 128 * 2 ** 20]) {
    // Two complete passes including a short final batch in the second.
    // A sparse file then checks stopping early with the same first 256 batches.
    const early = bytes > text.length;
    writeFileSync(file, text.slice(0, bytes));
    if (early) truncateSync(file, bytes);
    const steps = early ? prefix : Math.ceil((bytes - context) / batch);
    const expected = measure("CPython", [python, "-P", pyc], bytes, steps);
    const actual = measure("native ", [native], bytes, steps);
    if (expected !== actual) throw new Error("Host training reports differ");
    if (early && expected !== baseline) throw new Error("Training prefix changed");
    if (!baseline) baseline = expected;
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
