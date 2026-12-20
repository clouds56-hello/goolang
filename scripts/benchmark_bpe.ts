// Compare token count, vocabulary cost and held-out bits per source byte.
// Fit on the training split only. Keep every training option except the
// vocabulary and input files fixed. The original model uses an update
// budget. The rotary comparison uses four passes over each training split.
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const compiler = resolve(process.env.GOO_BIN || join(root, "target/release/goo"));
const python = process.env.GOO_PYTHON || "python3";
const rotary = Bun.argv[2] === "--rotary";
const inputs = Bun.argv.slice(rotary ? 3 : 2);
if (inputs.length !== 2) {
  throw new Error("Usage: bun run scripts/benchmark_bpe.ts [--rotary] TRAIN HELD_OUT");
}
const [train, heldOut] = inputs.map(x => resolve(x));
const env = Object.fromEntries(Object.entries(process.env).filter(([key]) =>
  !key.startsWith("GOO_") || key === "GOO_PYTHON_CONFIG"));
const settings = {
  ...env, GOO_PYTHON: python, GOO_DEVICE: "cpu", OMP_NUM_THREADS: "1",
  MKL_NUM_THREADS: "1", OPENBLAS_NUM_THREADS: "1",
};

function run(args: string[], options: Record<string, string> = {}) {
  const result = Bun.spawnSync(args, { cwd: root, env: { ...settings, ...options }, stderr: "inherit" });
  const text = result.stdout.toString();
  if (!result.success) throw new Error(args.join(" ") + "\n" + text);
  return text;
}

function measured(args: string[], options: Record<string, string> = {}) {
  const start = performance.now();
  const output = run(args, options);
  return { ms: Math.round(performance.now() - start), output };
}

const directory = mkdtempSync(join(tmpdir(), "goo-bpe-"));
try {
  const version = run([python, "-I", "-S", "--version"]).match(/\d+\.\d+/)?.[0];
  if (!version) throw new Error("Expected a CPython version");
  const build = (name: string) => {
    const file = join(directory, name);
    run([compiler, "build", "workloads/" + name, "-t", "native", "--python-version", version, "-o", file]);
    return file;
  };
  const prepare = build("prepare_tokens");
  const training = build(rotary ? "rotary_train" : "byte_lm");
  const bytes = readFileSync(train).length;
  const heldOutBytes = readFileSync(heldOut).length;
  console.log({ bytes, heldOutBytes, version });
  if (rotary) console.log("Rotary, 4 epochs, time includes startup, input scans and validation");
  const runs = [];
  for (const limit of [256, 320, 512]) {
    const vocab = join(directory, limit + ".bpe");
    const fit = measured([prepare, "fit", train, String(limit), vocab]);
    const size = Number(fit.output.match(/vocabulary size (\d+)/)?.[1]);
    if (!(size >= 256 && size <= limit)) throw new Error(fit.output);
    const corpus = join(directory, limit + ".bin");
    const validation = join(directory, limit + "_valid.bin");
    const encode = measured([prepare, "encode", vocab, train, corpus]);
    run([prepare, "encode", vocab, heldOut, validation]);
    const tokens = readFileSync(corpus).length / 2;
    const heldOutIds = readFileSync(validation);
    const predictions = heldOutIds.length / 2;
    if (tokens < 65 || predictions < 64) throw new Error("Provide longer input files for context 64");
    // Give every model the same single newline context. Score every
    // held-out byte, regardless of how long the first learned ID is.
    writeFileSync(validation, Buffer.concat([Buffer.from([10, 0]), heldOutIds]));
    console.log({ size, tokens, predictions, fitMs: fit.ms, encodeMs: encode.ms });
    runs.push({ size, corpus, validation, predictions, tokens });
  }
  const scores = [];
  for (let seed = 42; seed < 45; seed++) {
    for (let index = 0; index < runs.length; index++) {
      const { size, corpus, validation, predictions, tokens } = runs[(index + seed - 42) % runs.length];
      if (rotary) {
        const { ms, output } = measured([training, corpus, validation], {
          GOO_SAMPLER: "shuffle", GOO_SHUFFLE_BATCHES: "4", GOO_VOCAB_SIZE: String(size),
          GOO_CORPUS_FORMAT: "u16le", GOO_EVAL_FORMAT: "u16le", GOO_SEED: String(seed),
          GOO_EPOCHS: "4", GOO_CONTEXT: "64", GOO_BATCH_SIZE: "8", GOO_ACCUMULATE: "3",
          GOO_LAYERS: "2", GOO_WIDTH: "64", GOO_HEADS: "4", GOO_FF_WIDTH: "128",
        });
        const score = output.match(/^epoch 4 +loss (\S+) +correct \d+\/(\d+)$/m);
        if (!score || Number(score[2]) !== predictions) throw new Error(output);
        const bits = Number(score[1]) * predictions / (Math.LN2 * heldOutBytes);
        if (!Number.isFinite(bits)) throw new Error(output);
        const updates = 4 * Math.ceil((tokens - 1) / (64 * 8 * 3));
        const row = { seed, size, updates, seconds: ms / 1000, bitsPerByte: Number(bits.toFixed(5)) };
        console.log(row);
        scores.push(row);
        continue;
      }
      const output = run([training], {
        GOO_CORPUS: corpus, GOO_EVAL_CORPUS: validation, GOO_VOCAB_SIZE: String(size),
        GOO_CORPUS_FORMAT: "u16le", GOO_EVAL_FORMAT: "u16le", GOO_SEED: String(seed),
        GOO_STEPS: "128", GOO_LOSS_LAYOUT: "flat", GOO_TIMING: "1", GOO_BATCH_SIZE: "16",
        GOO_CONTEXT: "64", GOO_LAYERS: "2", GOO_WIDTH: "64", GOO_HEADS: "4", GOO_FF_WIDTH: "256",
      });
      const score = output.match(/step 128 +validation loss (\S+) +perplexity \S+ +(\d+) tokens/);
      const timing = output.match(/training (\S+) s +\d+ tokens\/s/);
      if (!score || !timing || Number(score[2]) !== predictions) throw new Error(output);
      const bits = Number(score[1]) * predictions / (Math.LN2 * heldOutBytes);
      if (!Number.isFinite(bits)) throw new Error(output);
      const row = { seed, size, seconds: Number(timing[1]), bitsPerByte: Number(bits.toFixed(5)) };
      console.log(row);
      scores.push(row);
    }
  }
  for (const { size } of runs) {
    const samples = scores.filter(item => item.size === size);
    const values = samples.map(item => item.bitsPerByte);
    const seconds = samples.map(item => item.seconds).sort((a, b) => a - b);
    const mean = values.reduce((sum, x) => sum + x, 0) / samples.length;
    console.log({ size, bitsPerByte: values, mean, medianSeconds: seconds[1] });
  }
} finally {
  rmSync(directory, { recursive: true, force: true });
}
