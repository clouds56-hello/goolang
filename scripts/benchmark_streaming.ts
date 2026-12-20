// Measure the training loop and peak process memory on Linux. Each sample
// starts a fresh process so allocator high-water marks are independent.
import { appendFileSync, mkdtempSync, rmSync, statSync, truncateSync, writeFileSync } from "node:fs";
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
const sentence = "Fine rain falls on the fields. The mist clears.";
const text = (sentence + "\n").repeat(1500);

function run(args: string[], env: Record<string, string> = {}) {
  const sample = Bun.spawnSync(args, {
    cwd: root,
    env: { ...process.env, ...env },
    stderr: "inherit",
  });
  if (!sample.success) throw new Error(args.join(" ") + "\n" + sample.stdout.toString());
  return sample;
}

function measure(
  host: string, command: string[], bytes: number, steps: number, sampler: string, format = "text",
  files = 1, fileBytes = statSync(file).size,
) {
  const sample = run(command, {
    GOO_DEVICE: "cpu",
    GOO_CUDA_GRAPH: "0",
    GOO_MODEL: "default",
    GOO_OPTIMIZER: "adamw",
    GOO_LEARNING_RATE: "0.003",
    GOO_WARMUP_STEPS: "0",
    GOO_DECAY_END: "0",
    GOO_MIN_LEARNING_RATE: "0",
    GOO_PRECISION: "fp32",
    GOO_SAMPLER: sampler,
    GOO_SEED: "42",
    GOO_SHUFFLE_BATCHES: "16",
    GOO_CHUNK_CHARS: "1024",
    GOO_STEPS: String(steps),
    GOO_TIMING: "1",
    GOO_CORPUS: file,
    GOO_CORPUS_FORMAT: format,
    GOO_TEXT_FIELD: "text",
    GOO_CHECKPOINT: "",
    GOO_RESUME: "",
    GOO_SAVE_STATE: "",
    GOO_SAVE_EVERY: "0",
    GOO_VOCAB_SIZE: "256",
    GOO_CONTEXT: "16",
    GOO_BATCH_SIZE: "16",
    GOO_MICRO_BATCH_SIZE: "16",
    GOO_WIDTH: "32",
    GOO_HEADS: "4",
    GOO_LAYERS: "1",
    GOO_FF_WIDTH: "64",
    GOO_LOSS_LAYOUT: "sequence",
    GOO_EVAL_CORPUS: "",
    GOO_EVAL_EVERY: "0",
  });
  const output = sample.stdout.toString().trim();
  const timing = /^training ([\d.]+) s  (\d+) tokens\/s$/m.exec(output);
  const examples = Math.min(steps * batch, bytes - files * context);
  if (!timing || !sample.resourceUsage ||
    Math.abs(+timing[1] * +timing[2] - examples * context) > +timing[1] + 1) {
    throw new Error("Expected a timing and peak RSS for the requested tokens\n" + output);
  }
  const mib = (sample.resourceUsage.maxRSS / 2 ** 20).toFixed(1);
  console.log(host, sampler, format, fileBytes, "file bytes,", bytes, "token bytes,",
    steps, "steps,", timing[2], "tokens/s,", mib, "MiB peak RSS");
  return output.replace(timing[0], "");
}

try {
  const version = run([python, "-I", "-S", "--version"]).stdout.toString().match(/\d+\.\d+/)?.[0];
  if (!version) throw new Error("Expected a CPython version");
  for (const [target, out] of [["python", pyc], ["native", native]]) {
    run([goo, "build", "workloads/byte_lm", "-t", target, "--python-version", version, "-o", out]);
  }
  for (const sampler of ["stream", "shuffle"]) {
    let baseline = "";
    for (const bytes of [prefix * batch + context, 65551, 128 * 2 ** 20]) {
      // Two complete passes including a short final batch in the second.
      // A sparse file then checks stopping early with the same first 256 batches.
      const early = bytes > text.length;
      writeFileSync(file, text.slice(0, bytes));
      if (early) truncateSync(file, bytes);
      const steps = early ? prefix : Math.ceil((bytes - context) / batch);
      const expected = measure("CPython", [python, "-P", pyc], bytes, steps, sampler);
      const actual = measure("native ", [native], bytes, steps, sampler);
      if (expected !== actual) throw new Error("Host training reports differ");
      if (early && expected !== baseline) throw new Error("Training prefix changed");
      if (!baseline) baseline = expected;
    }

    // Both JSON Lines runs visit every row. Grow metadata beyond the
    // whole-file limit while holding the model's input bytes fixed.
    const records = 128;
    const bytes = records * (sentence.length + 1);
    const steps = Math.ceil((bytes - context) / batch);
    writeFileSync(file, text.slice(0, bytes));
    const reference = measure("CPython", [python, "-P", pyc], bytes, steps, sampler);
    for (const padding of [0, 131072]) {
      const row = JSON.stringify({ text: sentence, metadata: "x".repeat(padding) }) + "\n";
      writeFileSync(file, "");
      for (let i = 0; i < records; i++) appendFileSync(file, row);
      const py = measure("CPython", [python, "-P", pyc], bytes, steps, sampler, "jsonl");
      const exe = measure("native ", [native], bytes, steps, sampler, "jsonl");
      if (py !== reference || exe !== reference) throw new Error("JSON Lines changed training");
    }

    // Stop at a complete shuffle group in the second file. Both inputs
    // must produce the same rows even when that file grows by 128 MiB.
    const first = join(dir, "first.txt");
    const second = join(dir, "second.txt");
    writeFileSync(file, JSON.stringify([{ path: "first.txt" }, { path: "second.txt" }]));
    writeFileSync(first, text.slice(0, 16 * batch + context));
    writeFileSync(second, text.slice(0, (prefix - 16) * batch + context));
    let previous = "";
    for (const extra of [0, 128 * 2 ** 20]) {
      truncateSync(second, (prefix - 16) * batch + context + extra);
      const total = statSync(first).size + statSync(second).size;
      const py = measure("CPython", [python, "-P", pyc], total, prefix, sampler, "shards", 2, total);
      const exe = measure("native ", [native], total, prefix, sampler, "shards", 2, total);
      if (py !== exe || (previous && previous !== py)) throw new Error("Shard prefix changed");
      previous = py;
    }
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
