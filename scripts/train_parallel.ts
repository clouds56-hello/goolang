// Run two Goo workers with a private file rendezvous and loopback only.
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

const { values, positionals } = parseArgs({ args: Bun.argv.slice(2), allowPositionals: true, options: {
  native: { type: "boolean", default: false },
} });
const training = positionals.length > 0;
if (training && (positionals.length !== 5 || positionals[0] !== "fine_tune")) {
  throw new Error("Expected [--native] fine_tune BASE FIRST SECOND OUTPUT");
}
const root = resolve(import.meta.dir, "..");
const goo = process.env.GOO_BIN || join(root, "target/release/goo");
const python = process.env.GOO_PYTHON || "python3";
const target = values.native ? "native" : "python";
const env = {
  ...process.env,
  // A CPU AdamW step can still ask PyTorch for a CUDA stream.
  CUDA_VISIBLE_DEVICES: "",
  GLOO_SOCKET_IFNAME: "lo",
  OMP_NUM_THREADS: "1",
  OPENBLAS_NUM_THREADS: "1",
  MKL_NUM_THREADS: "1",
};
const work = mkdtempSync(join(tmpdir(), "goo-parallel-"));

function launch(rank: number) {
  const app = join(work, values.native ? "worker" : "worker.pyc");
  const command = values.native ? [app] : [python, "-I", app];
  const store = pathToFileURL(join(work, "group")).href;
  return Bun.spawn([...command, String(rank), store, ...positionals], {
    cwd: training ? process.cwd() : work, env, stdout: "pipe", stderr: "inherit",
    timeout: training ? undefined : 150_000,
  });
}

const workers: ReturnType<typeof launch>[] = [];
try {
  const runtime = Bun.spawnSync([python, "-I", "-S", "--version"]);
  const version = runtime.stdout.toString().match(/\d+\.\d+/)?.[0];
  if (!runtime.success || !version) throw new Error("Expected a CPython interpreter");
  const app = join(work, values.native ? "worker" : "worker.pyc");
  const build = Bun.spawnSync([goo, "build", "workloads/parallel_records", "-t", target,
    "--python-version", version, "-o", app], { cwd: root, env, stderr: "inherit" });
  if (!build.success) throw new Error("Cannot compile the Goo worker");
  for (let rank = 0; rank < 2; rank++) workers.push(launch(rank));
  const reports = await Promise.all(workers.map(async (worker, rank) => {
    if (training) {
      for await (const chunk of worker.stdout) process.stdout.write(chunk);
      if (await worker.exited !== 0) throw new Error(`Worker ${rank} failed`);
      return "";
    }
    const output = await new Response(worker.stdout).text();
    if (await worker.exited !== 0) throw new Error(`Worker ${rank} failed\n${output}`);
    const lines = output.split("\n").filter(line => line.startsWith(`rank ${rank} `));
    if (lines.length !== 1) throw new Error("Missing worker report\n" + output);
    return lines[0];
  }));
  if (!training) console.log(reports.join("\n"));
} finally {
  for (const worker of workers) {
    if (worker.exitCode === null) worker.kill();
  }
  await Promise.allSettled(workers.map(worker => worker.exited));
  rmSync(work, { recursive: true, force: true });
}
