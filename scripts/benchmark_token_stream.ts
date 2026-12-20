// Time a native preprocessing executable on the same byte stream with
// different read sizes. Check every ID against independent whole-file
// merges. File generation and the reference stay outside the timing.
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

if (process.platform !== "linux") throw new Error("This benchmark reads Linux /proc peak memory");
const args = Bun.argv.slice(2);
if (args.length !== 3) {
  throw new Error("Usage: bun run scripts/benchmark_token_stream.ts PREPARE VOCAB SAMPLE");
}
const [command, vocabulary, sample] = args.map(path => resolve(path));
const rules = readFileSync(vocabulary);
const source = readFileSync(sample);
if (!source.length || !rules.subarray(0, 5).equals(Buffer.from("GBPE\x01")) || (rules.length - 5) % 4) {
  throw new Error("Use a nonempty sample and a GBPE version 1 file");
}

function reference(input: Buffer) {
  const ids = Uint16Array.from(input);
  let n = ids.length;
  for (let offset = 5; offset < rules.length; offset += 4) {
    const left = rules.readUInt16LE(offset);
    const right = rules.readUInt16LE(offset + 2);
    const id = 256 + (offset - 5) / 4;
    let output = 0;
    for (let index = 0; index < n; index++) {
      if (ids[index] === left && index + 1 < n && ids[index + 1] === right) {
        ids[output++] = id;
        index++;
      } else {
        ids[output++] = ids[index];
      }
    }
    n = output;
  }
  const packed = Buffer.alloc(2 * n);
  for (let i = 0; i < n; i++) packed.writeUInt16LE(ids[i], 2 * i);
  return packed;
}

const folder = mkdtempSync(join(tmpdir(), "goo-stream-"));
try {
  for (const size of [256 * 1024, 3 * 1024 * 1024 + 17]) {
    const path = join(folder, "input");
    const data = Buffer.alloc(size).fill(source);
    writeFileSync(path, data);
    const expected = reference(data);
    for (const chunk of [8192, 65536, 262144]) {
      const output = join(folder, `${size}-${chunk}.bin`);
      const start = performance.now();
      const child = Bun.spawn([command, "encode", vocabulary, path, output, String(chunk)], {
        stdout: "pipe", stderr: "inherit",
      });
      // The wait status can include the parent's resident memory before
      // exec. Read the encoder's own high-water mark after exec instead.
      let peakKiB = 0;
      const poll = setInterval(() => {
        try {
          const status = readFileSync(`/proc/${child.pid}/status`, "utf8");
          const match = status.match(/^VmHWM:\s+(\d+) kB$/m);
          if (match) peakKiB = Math.max(peakKiB, Number(match[1]));
        } catch (error) {
          if ((error as NodeJS.ErrnoException).code !== "ENOENT") throw error;
        }
      }, 5);
      const code = await child.exited;
      clearInterval(poll);
      const seconds = (performance.now() - start) / 1000;
      const stdout = (await new Response(child.stdout).text()).trim();
      const summary = `${size} bytes, ${expected.length / 2} tokens`;
      if (code !== 0 || stdout !== summary || !peakKiB ||
          !readFileSync(output).equals(expected)) {
        throw new Error(`${summary} at ${chunk}: ${stdout}`);
      }
      console.log(JSON.stringify({
        size, chunk, tokens: expected.length / 2,
        seconds: +seconds.toFixed(3), mibPerSecond: +(size / 2 ** 20 / seconds).toFixed(3),
        peakMiB: +(peakKiB / 1024).toFixed(2),
      }));
    }
  }
} finally {
  rmSync(folder, { recursive: true, force: true });
}
