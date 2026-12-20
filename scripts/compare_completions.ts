// Measure generalization to letter pairs absent from training. Keep
// the splits, update count and tokenizer fixed across all three seeds.
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const python = process.env.GOO_PYTHON || "python3";
const target = process.env.GOO_HOST || "python";
const select = process.argv.includes("--select");
const transfer = process.argv.includes("--shift");
const rank = process.argv.find(arg => arg.startsWith("--rank="))?.slice(7);
if (rank !== undefined && (select || !/^[1-9][0-9]*$/.test(rank) || Number(rank) > 32)) {
  throw new Error("Choose --rank=1 through --rank=32 or --select");
}
if (transfer && !rank) throw new Error("Use --shift with --rank=N");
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

function examples(path: string, offsets: number[], shift = false) {
  const alphabet = "abcdefgh";
  const rows: string[] = [];
  for (let i = 0; i < alphabet.length; i++) {
    for (const offset of offsets) {
      const pair = (start: number) => alphabet[start % alphabet.length] + alphabet[(start + offset) % alphabet.length];
      const prompt = (shift ? "next " : "copy ") + pair(i) + ": ";
      rows.push(JSON.stringify({ prompt, completion: pair(shift ? i + 1 : i) + "\n" }));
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
  const prior = join(dir, "prior.jsonl");
  if (transfer) examples(prior, [0, 2, 5, 7]);
  examples(train, [0, 2, 5, 7], transfer);
  examples(valid, [1, 4], transfer);
  examples(test, [3, 6], transfer);
  const score = (path: string) => summary(run([...command, "score_records", path, test]));
  const heading = rank
    ? "seed | full validation | rank " + rank + " validation | full test | rank " + rank + " test"
    : select
      ? "seed | selected epoch | final validation | selected validation | final test | selected test"
      : "seed | initial test | final validation | final test (loss, correct tokens, correct rows)";
  console.log(target, transfer ? "shift " + heading : heading);
  for (const seed of ["7", "42", "123"]) {
    const start = transfer ? join(dir, "start.pt") : base;
    run(command, { GOO_STEPS: "8", GOO_SAVE_STATE: start, GOO_SEED: seed, GOO_LAYERS: "2" });
    if (transfer) {
      run([...command, "fine_tune", start, prior, base], {
        GOO_EPOCHS: "128", GOO_BATCH_SIZE: "32", GOO_SEED: seed,
      });
    }
    const settings = { GOO_EVAL_RECORDS: valid, GOO_EPOCHS: "128", GOO_BATCH_SIZE: "32", GOO_SEED: seed };
    const log = run([...command, "fine_tune", base, train, tuned], settings).split("\n");
    const prefix = "epoch 128 validation ";
    if (log.length !== 256 || !log[255].startsWith(prefix)) throw new Error("Incomplete training run");
    const final = summary(log[255].slice(prefix.length));
    if (rank) {
      const merged = join(dir, "merged.pt");
      const adapted = run([...command, "fine_tune", base, train, merged], {
        ...settings, GOO_LORA_RANK: rank,
      }).split("\n");
      const trainable = 2 * 2 * Number(rank) * (32 + 64);
      const expected = "adapter rank " + rank + " trainable parameters " + trainable + " frozen parameters 34304";
      if (adapted.length !== 257 || adapted[0] !== expected || !adapted[256].startsWith(prefix)) {
        throw new Error("Unexpected adapter training report");
      }
      const validation = adapted[256].slice(prefix.length);
      if (run([...command, "score_records", merged, valid]) !== validation) {
        throw new Error("Reopened model has a different validation score");
      }
      console.log(seed, "|", final, "|", summary(validation), "|", score(tuned), "|", score(merged));
      continue;
    }
    if (!select) {
      console.log(seed, "|", score(base), "|", final, "|", score(tuned));
      continue;
    }
    const chosen = join(dir, "chosen.pt");
    const reports = run([...command, "fine_tune", base, train, chosen], {
      ...settings, GOO_SELECT_EPOCH: "best",
    }).split("\n");
    const scores = log.filter((_, i) => i % 2 === 1).map(line => line.split(" validation ")[1]);
    const losses = scores.map(line => JSON.parse(line).loss);
    const winner = losses.indexOf(Math.min(...losses));
    if (reports.pop() !== "selected epoch " + (winner + 1) || reports.join("\n") !== log.join("\n")) {
      throw new Error("Unexpected winner or change to training");
    }
    const selected = run([...command, "score_records", chosen, valid]);
    if (selected !== scores[winner]) throw new Error("Published model has a different validation score");
    console.log(seed, "|", winner + 1, "|", final, "|", summary(selected), "|", score(tuned), "|", score(chosen));
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
