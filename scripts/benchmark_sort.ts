// Check native and Wasm integer sorting against a stable independent
// ordering. Optionally compare complete tokenizer fits on a real file.
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const current = process.env.GOO_BIN || join(root, "target/release/goo");
const previous = process.env.GOO_COMPARE;
const compilers = previous ? [previous, current] : [current];
const rounds = Number(process.env.GOO_ROUNDS || "5");
const corpus = Bun.argv[2] && resolve(Bun.argv[2]);
const wasmHost = readFileSync(join(root, "src/wasm/run.js"), "utf8");
if (!Number.isSafeInteger(rounds) || rounds < 1 || Bun.argv.length > 3) {
  throw new Error("Use a positive GOO_ROUNDS and at most one path to a training corpus");
}

function reference(mode: string, size: number) {
  const values = Array.from({ length: size }, (_, i) => (Math.imul(i, 1664525) + 1013904223) | 0);
  const key = mode === "keyed" ? (x: number) => x >> 21 : (x: number) => x;
  let total = 0;
  for (let round = 0; round < 6; ++round) {
    const order = [...values].sort((a, b) => (round % 2 ? -1 : 1) * (key(a) - key(b)));
    for (let i = 0; i < size; ++i) total = Math.imul(total, 65599) ^ (order[i] + i);
  }
  return String(total);
}

function run(command: string[]) {
  const result = Bun.spawnSync(command, { cwd: root, stderr: "inherit" });
  if (!result.success) throw new Error(command.join(" "));
  return result.stdout.toString().trim();
}

function measure(label: string, test: (id: number, round: number) => number) {
  const samples = compilers.map(() => [] as number[]);
  for (let round = 0; round < rounds; round++) {
    const order = [...compilers.keys()];
    for (const id of round % 2 ? order.reverse() : order) samples[id].push(test(id, round));
  }
  for (const [i, times] of samples.entries()) {
    times.sort((a, b) => a - b);
    const median = (times[Math.floor((rounds - 1) / 2)] + times[Math.floor(rounds / 2)]) / 2;
    const name = previous && i === 0 ? "previous" : "current";
    console.log(label, name, median.toFixed(1), "ms", times.map(x => x.toFixed(1)).join(", "));
  }
}

const directory = mkdtempSync(join(tmpdir(), "goo-order-"));
try {
  let rules: Buffer | undefined;
  for (const target of ["native", "wasm"]) {
    function build(source: string, name: string) {
      return compilers.map((compiler, index) => {
        const output = join(directory, `${name}_${index}.${target}`);
        run([compiler, "build", source, "-t", target, "-o", output]);
        return target === "native" ? [output] : [process.execPath, "-e", wasmHost, output, "_start"];
      });
    }
    const commands = build("workloads/integer_sort.goo", "order");
    for (const size of [4096, 65536, 262144]) {
      for (const mode of ["direct", "keyed"]) {
        const expected = reference(mode, size);
        measure(`${target} ${mode} ${size}`, id => {
          const start = performance.now();
          const observed = run([...commands[id], mode, String(size)]);
          const elapsed = performance.now() - start;
          if (observed !== expected) throw new Error(`expected ${expected}, received ${observed}`);
          return elapsed;
        });
      }
    }
    if (corpus) {
      const programs = build("workloads/prepare_tokens", "prepare");
      measure(`${target} fit`, (id, round) => {
        const path = join(directory, `${target}_${id}_${round}.bpe`);
        const start = performance.now();
        run([...programs[id], "fit", corpus, "512", path]);
        const elapsed = performance.now() - start;
        const data = readFileSync(path);
        rules ??= data;
        if (!data.equals(rules)) throw new Error("byte-pair rules differ");
        return elapsed;
      });
    }
  }
} finally {
  rmSync(directory, { recursive: true, force: true });
}
