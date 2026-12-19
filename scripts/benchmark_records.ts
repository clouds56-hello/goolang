// Compare prebuilt line readers on the same verified inputs. Include
// process startup in the timing. Keep compilation outside the measurements.
import { closeSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const current = process.env.GOO_BIN || join(root, "target/release/goo");
const previous = process.env.GOO_COMPARE;
const rounds = Number(process.env.GOO_ROUNDS || "3");
const mib = Number(process.env.GOO_MIB || "1");
const hosts = (process.env.GOO_HOSTS || "native,python").split(",");
if (![rounds, mib].every(value => Number.isSafeInteger(value) && value >= 1)) {
  throw new Error("Use positive whole numbers for GOO_ROUNDS and GOO_MIB");
}
if (!hosts.every(host => ["python", "native", "node", "bun"].includes(host))) {
  throw new Error("GOO_HOSTS accepts a comma-separated list of native, python, node and bun");
}

const plain = `use std::env::arg;
use std::fs::read_lines;

fn main() {
  let mut lines = 0n;
  let mut size = 0n;
  for result in read_lines(arg(0).unwrap_or("")) {
    assert(result.is_ok());
    lines += 1n;
    size += int(result.unwrap_or("").len());
  }
  println(lines, size);
}
`;
function run(command: string[]) {
  const result = Bun.spawnSync(command, { cwd: root, stderr: "inherit" });
  if (!result.success) throw new Error("Failed to execute " + command[0]);
  return result.stdout.toString();
}

const python = process.env.GOO_PYTHON || "python3";
const version = hosts.includes("python") ? run([python, "--version"]).match(/3\.\d+/)?.[0] : "";
if (version === undefined) throw new Error("Expected a CPython interpreter");
const runner = readFileSync(join(root, "src/wasm/run.js"), "utf8");
function build(label: string, compiler: string, host: string, json: boolean) {
  const target = host === "bun" || host === "node" ? "wasm" : host;
  const binary = join(dir, label + (json ? "-json." : "-text.") + target);
  const source = json ? "examples/jsonl_stats.goo" : join(dir, "count.goo");
  const flags = host === "python" && version ? ["--python-version", version] : [];
  run([compiler, "build", source, "-t", target, ...flags, "-o", binary]);
  const command = target === "wasm"
    ? [host, "-e", runner, binary, "_start", input]
    : target === "python" ? [python, "-I", "-S", binary, input] : [binary, input];
  return { label, command, size: Bun.file(binary).size };
}

const samples = [
  { label: "LF", text: "a".repeat(511), ending: "\n", json: false },
  { label: "CRLF", text: "a".repeat(510), ending: "\r\n", json: false },
  { label: "short", text: "Rain on a winter morning.", ending: "\n", json: true },
  { label: "long", text: "The rain stopped. ".repeat(200), ending: "\n", json: true },
  { label: "unicode", text: "海边的一场雨🌧️".repeat(32), ending: "\r\n", json: true },
  { label: "escaped", text: "one\n\"two\"\\end\t三".repeat(16), ending: "\n", json: true },
];

const selected = process.env.GOO_SELECT?.split(",") ?? samples.map(sample => sample.label);
if (selected.some(label => !samples.some(sample => sample.label === label))) {
  throw new Error("Unknown GOO_SELECT entry. Choose " + samples.map(sample => sample.label).join(", "));
}

function writeRows(input: string, row: string, n: number) {
  const block = Math.max(1, Math.floor(2 ** 20 / Buffer.byteLength(row)));
  const data = Buffer.from(row.repeat(block));
  const fd = openSync(input, "w");
  try {
    while (n >= block) {
      writeFileSync(fd, data);
      n -= block;
    }
    if (n) writeFileSync(fd, row.repeat(n));
  } finally {
    closeSync(fd);
  }
}

const dir = mkdtempSync(join(tmpdir(), "goo-records-"));
const input = join(dir, "rows");
try {
  writeFileSync(join(dir, "count.goo"), plain);
  for (const json of [false, true]) {
    const inputs = samples.filter(x => x.json === json && selected.includes(x.label));
    if (!inputs.length) continue;
    for (const host of hosts) {
      const builds = [build("current", current, host, json)];
      if (previous) builds.unshift(build("previous", previous, host, json));
      for (const sample of inputs) {
        const { text, ending } = sample;
        const row = (json ? JSON.stringify({ text }) : text) + ending;
        const n = Math.ceil(mib * 2 ** 20 / Buffer.byteLength(row));
        const bytes = Buffer.byteLength(row) * n;
        writeRows(input, row, n);
        const expected = json
          ? input + "\nvalid=" + n + " rejected=0 text_bytes=" + Buffer.byteLength(text) * n + "\n"
          : n + " " + text.length * n + "\n";
        const results = builds.map(build => ({ ...build, times: [] as number[] }));
        for (let i = 0; i < rounds; i++) {
          for (const { command, times } of i % 2 === 0 ? results : [...results].reverse()) {
            const start = Bun.nanoseconds();
            const output = run(command);
            const seconds = (Bun.nanoseconds() - start) / 1e9;
            if (output !== expected) throw new Error("Unexpected output " + output.slice(0, 300));
            times.push(seconds);
          }
        }
        for (const { label, size, times } of results) {
          times.sort((a, b) => a - b);
          const median = (times[Math.floor(rounds / 2)] + times[Math.floor((rounds - 1) / 2)]) / 2;
          console.log(host, sample.label, label, n, "rows", size, "artifact bytes",
            median.toFixed(3), "s", (bytes / 2 ** 20 / median).toFixed(2), "MiB/s");
        }
      }
    }
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
