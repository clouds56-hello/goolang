// Measure generalization to letter pairs absent from training. Keep
// the splits, update count and tokenizer fixed across all three seeds.
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const python = process.env.GOO_PYTHON || "python3";
const target = process.env.GOO_HOST || "python";
if (!["python", "native"].includes(target)) throw new Error("Use GOO_HOST=python or native");
const clean = Object.fromEntries(Object.entries(process.env).filter(([key]) => !key.startsWith("GOO_")));
const env = {
  ...clean, GOO_PYTHON: python, GOO_DEVICE: "cpu",
  OMP_NUM_THREADS: "1", MKL_NUM_THREADS: "1", OPENBLAS_NUM_THREADS: "1",
};

function run(command: string[], settings: Record<string, string> = {}) {
  const result = Bun.spawnSync(command, { cwd: root, env: { ...env, ...settings }, stderr: "inherit" });
  if (!result.success) throw new Error(result.stdout.toString() || "Failed to execute " + command[0]);
  return result.stdout.toString().trim();
}

function examples(path: string, offsets: number[]) {
  const alphabet = "abcdefgh";
  const rows: string[] = [];
  for (let i = 0; i < alphabet.length; i++) {
    for (const offset of offsets) {
      const pair = alphabet[i] + alphabet[(i + offset) % alphabet.length];
      rows.push(JSON.stringify({ prompt: "copy " + pair + ": ", completion: pair + "\n" }));
    }
  }
  writeFileSync(path, rows.join("\n") + "\n");
}

function summary(line: string) {
  const data = JSON.parse(line);
  if (data.rows !== 16 || data.tokens !== 48 || data.batches !== 1 || !Number.isFinite(data.loss)) {
    throw new Error("Unexpected record counts or loss " + line);
  }
  return [data.loss.toFixed(5), data.correct_tokens, data.correct_rows].join(" ");
}

const dir = mkdtempSync(join(tmpdir(), "goo-pairs-"));
try {
  const program = join(dir, target === "python" ? "byte_lm.pyc" : "trainer");
  const version = run([python, "-I", "-S", "--version"]).match(/\d+\.\d+/)?.[0];
  if (!version) throw new Error("Cannot determine the CPython version");
  run([goo, "build", "workloads/byte_lm", "-t", target, "--python-version", version, "-o", program]);
  const command = target === "python" ? [python, "-I", program] : [program];
  const [train, valid, test, base, tuned] = ["train.jsonl", "valid.jsonl", "test.jsonl", "base.pt", "tuned.pt"]
    .map(name => join(dir, name));
  // Each letter appears equally often in each position of every split.
  examples(train, [0, 2, 5, 7]);
  examples(valid, [1, 4]);
  examples(test, [3, 6]);
  const score = (path: string) => summary(run([...command, "score_records", path, test]));
  console.log(target, "seed | initial test | final validation | final test (loss, correct tokens, correct rows)");
  for (const seed of ["7", "42", "123"]) {
    run(command, { GOO_STEPS: "8", GOO_SAVE_STATE: base, GOO_SEED: seed, GOO_LAYERS: "2" });
    const log = run([...command, "fine_tune", base, train, tuned], {
      GOO_EVAL_RECORDS: valid, GOO_EPOCHS: "128", GOO_BATCH_SIZE: "32", GOO_SEED: seed,
    }).split("\n");
    const prefix = "epoch 128 validation ";
    if (log.length !== 256 || !log[255].startsWith(prefix)) throw new Error("Incomplete training run");
    console.log(seed, "|", score(base), "|", summary(log[255].slice(prefix.length)), "|", score(tuned));
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
