// CLI host for Bun and Node. Refresh views after a possible memory.grow.
const fs = require("node:fs");

let instance;
function input(value, destination, capacity) {
  if (value === undefined) return -1;
  const bytes = Buffer.from(value, "utf8");
  if (destination && bytes.length <= capacity) {
    new Uint8Array(instance.exports.memory.buffer, destination, capacity).set(bytes);
  }
  return bytes.length;
}

function argument(index, destination, capacity) {
  // The runner receives the binary path and entry point first.
  return input(index < 0 ? undefined : process.argv[3 + index], destination, capacity);
}

function environment(key, destination, capacity) {
  const memory = instance.exports.memory.buffer;
  const size = new DataView(memory).getUint32(key, true);
  const name = Buffer.from(memory, key + 4, size).toString("utf8");
  if (!name || name.includes("=") || name.includes("\0") || !Object.hasOwn(process.env, name)) return -1;
  return input(process.env[name], destination, capacity);
}

function fd_write(fd, vectors, count, written) {
  if (fd !== 1 && fd !== 2) return 8; // BADF
  const buffer = instance.exports.memory.buffer;
  const memory = new DataView(buffer);
  let total = 0;
  for (let i = 0; i < count; i++) {
    const ptr = memory.getUint32(vectors + i * 8, true);
    const size = memory.getUint32(vectors + i * 8 + 4, true);
    const n = fs.writeSync(fd, new Uint8Array(buffer, ptr, size));
    total += n;
    if (n < size) break;
  }
  memory.setUint32(written, total, true);
  return 0;
}

try {
  const binary = fs.readFileSync(process.argv[1]);
  instance = new WebAssembly.Instance(new WebAssembly.Module(binary), {
    wasi_snapshot_preview1: { fd_write },
    goo: { argument, environment },
  });
  instance.exports[process.argv[2] ?? "_start"]();
} catch (error) {
  console.error(error.stack || error.message);
  process.exitCode = 1;
}
