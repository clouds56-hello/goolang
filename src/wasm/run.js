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

function payload(key) {
  const memory = instance.exports.memory.buffer;
  const size = new DataView(memory).getUint32(key, true);
  return Buffer.from(memory, key + 4, size);
}

function environment(key, destination, capacity) {
  const name = payload(key).toString("utf8");
  if (!name || name.includes("=") || name.includes("\0") || !Object.hasOwn(process.env, name)) return -1;
  return input(process.env[name], destination, capacity);
}

// Use negative errno internally so a read can also return its byte count.
function regular_file(path, flags, operation) {
  const name = payload(path).toString("utf8");
  if (!name || name.includes("\0")) return -22;
  try {
    const fd = fs.openSync(name, flags | fs.constants.O_NONBLOCK);
    try {
      const info = fs.fstatSync(fd);
      if (info.isDirectory()) return -21;
      if (!info.isFile()) return -95;
      return operation(fd, info.size);
    } finally {
      fs.closeSync(fd);
    }
  } catch (error) {
    return Number.isInteger(error.errno) && error.errno ? -Math.abs(error.errno) : -5;
  }
}

function read_file(path, position, limit, destination, capacity) {
  const max = 16 * 1024 * 1024;
  const raw = payload(position);
  if (limit < -1 || limit > max || raw.length > 7 || (raw[raw.length - 1] & 128)) return -22;
  let offset = 0;
  for (let i = raw.length - 1; i >= 0; i--) offset = offset * 256 + raw[i];
  if (!Number.isSafeInteger(offset)) return -22;
  return regular_file(path, fs.constants.O_RDONLY, (fd, size) => {
    const available = Math.max(0, size - offset);
    const count = limit < 0 ? available : Math.min(limit, available);
    if (count > max) return -27;
    if (destination === 0) return count;
    if (count !== capacity) return -5;
    const data = new Uint8Array(instance.exports.memory.buffer, destination, capacity);
    let used = 0;
    while (used < count) {
      const n = fs.readSync(fd, data, used, count - used, offset + used);
      if (!n) return -5;
      used += n;
    }
    return count;
  });
}

function write_file(path, contents, append) {
  const { O_WRONLY, O_CREAT, O_APPEND } = fs.constants;
  return -regular_file(path, O_WRONLY | O_CREAT | (append ? O_APPEND : 0), fd => {
    if (!append) fs.ftruncateSync(fd, 0);
    const data = payload(contents);
    let used = 0;
    while (used < data.length) {
      const n = fs.writeSync(fd, data, used, data.length - used);
      if (!n) return -5;
      used += n;
    }
    return 0;
  });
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
    goo: { argument, environment, read_file, write_file },
  });
  instance.exports[process.argv[2] ?? "_start"]();
} catch (error) {
  console.error(error.stack || error.message);
  process.exitCode = 1;
}
