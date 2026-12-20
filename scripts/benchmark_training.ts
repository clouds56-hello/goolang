// Compare the same native Goo training program with and without CUDA replay.
// Each sample starts a fresh process. Only the training loop times itself.
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const precision = process.env.GOO_PRECISION ?? "fp32";
const dir = mkdtempSync(join(tmpdir(), "goo-training-"));
const native = join(dir, "byte_lm");

function run(args: string[], env: Record<string, string> = {}) {
  const result = Bun.spawnSync(args, {
    cwd: root,
    env: { ...process.env, ...env },
    stderr: "inherit",
  });
  if (!result.success) throw new Error(args.join(" ") + "\n" + result.stdout.toString());
  return result.stdout.toString().trim();
}

function measure(steps: number, replay: boolean) {
  const output = run([native], {
    PYTHONPATH: dir,
    GOO_DEVICE: "cuda",
    GOO_CUDA_GRAPH: replay ? "1" : "0",
    GOO_MODEL: "kernel",
    GOO_OPTIMIZER: "adamw",
    GOO_LEARNING_RATE: "0.003",
    GOO_WARMUP_STEPS: "0",
    GOO_DECAY_END: "0",
    GOO_MIN_LEARNING_RATE: "0",
    GOO_PRECISION: precision,
    GOO_STEPS: String(steps),
    GOO_TIMING: "1",
    GOO_CORPUS: "",
    GOO_CORPUS_FORMAT: "text",
    GOO_SEED: "42",
    GOO_SAMPLER: "random",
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
  const time = /^training ([\d.]+) s  (\d+) tokens\/s$/m.exec(output);
  const loss = /^cuda  fixed batch loss ([\d.]+) -> ([\d.]+)$/m.exec(output);
  if (!time || !loss || !(+time[1] > 0 && +time[2] > 0 && +loss[1] > +loss[2])) {
    throw new Error("Expected timing and decreasing loss\n" + output);
  }
  return { seconds: +time[1], rate: +time[2], before: loss[1], after: loss[2] };
}

try {
  run([goo, "build", "workloads/train_ops", "-t", "extension", "--cuda", "-o", join(dir, "train_ops.so")]);
  run([goo, "build", "workloads/byte_lm", "-t", "native", "-o", native]);
  for (const steps of [64, 512]) {
    const eager: ReturnType<typeof measure>[] = [];
    const replay: ReturnType<typeof measure>[] = [];
    for (let round = 0; round < 5; round++) {
      for (const capture of round % 2 ? [true, false] : [false, true]) {
        const sample = measure(steps, capture);
        (capture ? replay : eager).push(sample);
      }
    }
    for (const [mode, samples] of [["eager", eager], ["replay", replay]] as const) {
      samples.sort((a, b) => a.seconds - b.seconds);
      const { seconds, rate, before, after } = samples[2];
      console.log(precision, steps, mode, "median", seconds, "s,", rate, "tokens/s, loss", before, "->", after);
      console.log("  samples (s)", samples.map(s => s.seconds).join(", "));
    }
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
