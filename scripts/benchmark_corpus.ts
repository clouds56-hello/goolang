// Measure the standalone corpus scanner. Build outside the timed section,
// and check every output against independent counts for the input bytes.
import { closeSync, mkdtempSync, openSync, rmSync, truncateSync, writeFileSync, writeSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const current = process.env.GOO_BIN || join(root, "target/release/goo");
const previous = process.env.GOO_COMPARE;
const mib = Number(process.env.GOO_MIB || "64");
const rounds = Number(process.env.GOO_ROUNDS || "3");
if (!Number.isSafeInteger(mib) || mib < 1 || !Number.isSafeInteger(rounds) || rounds < 1) {
  throw new Error("Use positive whole numbers for GOO_MIB and GOO_ROUNDS");
}

function run(args: string[], cwd: string) {
  const result = Bun.spawnSync(args, { cwd, stderr: "inherit" });
  if (!result.success) throw new Error(args.join(" "));
  return result;
}

const dir = mkdtempSync(join(tmpdir(), "goo-corpus-"));
const path = join(dir, "shard");
function prepare(text: boolean) {
  const length = mib * 2 ** 20;
  if (!text) {
    writeFileSync(path, "");
    truncateSync(path, length);
    return { size: length, bytes: length, lines: 1 };
  }
  // Three records per unit with LF, CRLF and CR. Each CRLF loses one
  // byte after normalization. A UTF-8 code point can span a chunk edge.
  const unit = "The sun rose over the hills.\n海面上升起了月亮。\r\nA rainy night in the valley.\r";
  const block = Buffer.from(unit.repeat(1024));
  const blocks = Math.ceil(length / block.length);
  const fd = openSync(path, "w");
  try {
    for (let i = 0; i < blocks; i++) {
      let offset = 0;
      while (offset < block.length) {
        const n = writeSync(fd, block, offset, block.length - offset);
        if (!n) throw new Error("Could not finish the shard");
        offset += n;
      }
    }
  } finally {
    closeSync(fd);
  }
  const size = blocks * block.length;
  return { size, bytes: size - blocks * 1024, lines: blocks * 3072 };
}

try {
  const builds = previous ? [["previous", previous], ["current", current]] : [["current", current]];
  for (const [name, compiler] of builds) {
    run([compiler, "build", "examples/corpus_stats.goo", "-t", "native", "-o", join(dir, name)], root);
  }
  for (const text of [false, true]) {
    const { size, bytes, lines } = prepare(text);
    const expected = "shard bytes=" + bytes + " lines=" + lines + " windows=" + (bytes - 16) + "\n";
    const records = builds.map(([name]) => ({ name, times: [] as number[], peak: 0 }));
    for (let i = 0; i < rounds; i++) {
      for (const build of i % 2 === 0 ? records : [...records].reverse()) {
        const start = Bun.nanoseconds();
        const result = run([join(dir, build.name), "shard"], dir);
        const seconds = (Bun.nanoseconds() - start) / 1e9;
        if (result.stdout.toString() !== expected) throw new Error(result.stdout.toString());
        build.times.push(seconds);
        build.peak = Math.max(build.peak, result.resourceUsage!.maxRSS);
      }
    }
    for (const {name, times, peak} of records) {
      times.sort((a, b) => a - b);
      const median = (times[Math.floor(rounds / 2)] + times[Math.floor((rounds - 1) / 2)]) / 2;
      console.log(text ? "text" : "sparse", name, size, "bytes", rounds, "runs",
        median.toFixed(3), "s median", (size / 2 ** 20 / median).toFixed(1), "MiB/s",
        (peak / 2 ** 20).toFixed(1), "MiB peak RSS");
    }
  }
} finally {
  rmSync(dir, { recursive: true, force: true });
}
