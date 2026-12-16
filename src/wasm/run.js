// Minimal WASI Preview 1 stdout host for "goo run". Bun and Node both expose
// WebAssembly and node:fs. Read fresh views because memory.grow detaches them.
const fs = require("node:fs");

let instance;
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
  });
  instance.exports[process.argv[2] ?? "_start"]();
} catch (error) {
  console.error(error.stack || error.message);
  process.exitCode = 1;
}
