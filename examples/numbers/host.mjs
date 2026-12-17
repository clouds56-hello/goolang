// Build the numbers package first. Optionally pass a different .wasm path.
import { readFileSync } from "node:fs";

const path = process.argv[2] ?? new URL("./build/numbers.wasm", import.meta.url);
const { instance } = await WebAssembly.instantiate(readFileSync(path));
const api = instance.exports;

function read_string(pointer) {
  const buffer = api.memory.buffer;
  const length = new DataView(buffer).getUint32(pointer, true);
  const value = new TextDecoder().decode(new Uint8Array(buffer, pointer + 4, length));
  api.goo_release(pointer);
  return value;
}

console.log("gcd", api.gcd(54, 24));
console.log(read_string(api.describe(api.SMALLEST_PRIME.value)));
console.log(read_string(api.describe(97)));
api.goo_reset();
