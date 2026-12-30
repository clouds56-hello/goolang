// The build and the playground call the same Rust compiler. No source
// leaves the browser and the executed module can only write to stdout.
export interface CheckedFunction {
  name: string;
  params: unknown[];
  result: unknown;
  result_slots?: number[];
  locals: number;
  body: unknown[];
}
export interface SourceSpan {
  file: number;
  start: number;
  end: number;
}
export interface HirTarget {
  declaration: number;
  type_arguments?: Record<string, string>;
}
export interface HirNode {
  kind: string;
  span: SourceSpan;
  expansion?: number;
  label?: string;
  ty?: string;
  effects?: { buffer: string; access: "read" | "write" | "read_write" }[];
  coerced_to?: string;
  dispatch?: "python" | "wrapping_i32" | "primitive" | "function" | "multi" | "indirect" | "concatenation";
  target?: HirTarget;
  alternatives?: HirTarget[];
  children?: HirNode[];
}
interface TypeRequirements {
  name: string;
  function?: number;
  signature: string;
  declared: string[];
  inferred: string[];
}
export interface Artifacts {
  tile_plans?: Record<string, { source: SourceSpan; host: number | null; listing: string; json: string }>;
  hir: {
    files: Record<number, string>;
    functions: {
      name: string;
      signature: string;
      span: SourceSpan;
      params: { pattern: string; span: SourceSpan; ty: string; default?: HirNode }[];
      result: string;
      implicit_python_result?: boolean;
      linked_function: number | null;
      body: HirNode;
    }[];
    type_requirements?: TypeRequirements[];
  };
  // MIR functions use the linked IDs before backend-only workers are added.
  mir: string[];
  mir_json: string;
  ir_json: string;
  ir: {
    functions: CheckedFunction[];
    entry: number | null;
    constants: Record<string, unknown>;
    type_requirements?: TypeRequirements[];
    python_imports?: string[];
    python_classes?: Record<string, {
      name: string;
      base: string;
      methods: Record<string, { function: number; is_static: boolean; decorators?: string[] }>;
    }>;
  };
  bytecode: { name: string; bytes: number; body: string }[];
  wasm: string | null;
  wasm_error: string | null;
  pyc: string | null;
  python_error: string | null;
}
export type Compilation = Artifacts | { error: string };
export interface Request {
  source: string;
  minor: number;
  target?: string;
  execute: boolean;
}
export interface Response {
  compilation: Compilation;
  output?: string;
  runtimeError?: string;
}

interface CompilerExports extends WebAssembly.Exports {
  memory: WebAssembly.Memory;
  prepare: (size: number) => number;
  compile: () => number;
  result: () => number;
}

export const sourceLimit = 32 * 1024;
const outputLimit = 64 * 1024;

export function compiler(module: WebAssembly.Module) {
  const api = new WebAssembly.Instance(module).exports as CompilerExports;
  const encode = new TextEncoder();
  const decode = new TextDecoder();
  return (source: string, minor = 14, target = "cuda"): Compilation => {
    if (encode.encode(source).length > sourceLimit) return { error: "The playground accepts up to 32 KiB of Goo source." };
    const input = encode.encode(JSON.stringify({ source, minor, target }));
    const pointer = api.prepare(input.length);
    new Uint8Array(api.memory.buffer, pointer, input.length).set(input);
    const size = api.compile();
    if (size > 12 * 1024 * 1024) return { error: "Compiler output is too large. Try a smaller program." };
    const result = JSON.parse(decode.decode(new Uint8Array(api.memory.buffer, api.result(), size)));
    if (result.ir_json) {
      // The display tree crosses a worker boundary. Preserve wide integer
      // tokens as decimal strings there, including the u64 bits of float
      // and complex constants. Consume quoted tokens whole so digit
      // sequences in user strings are never changed.
      const display = result.ir_json.replace(/"(?:[^"\\]|\\.)*"|-?\d{16,}/g,
        (token: string) => token.startsWith('"') ? token : '"' + token + '"');
      result.ir = JSON.parse(display);
    }
    return result;
  };
}

export function decode(data: string) {
  const binary = atob(data);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
  return bytes;
}

export async function run(artifacts: Artifacts): Promise<string> {
  if (!artifacts.wasm) throw new Error(artifacts.wasm_error || "WebAssembly is unavailable for this package.");
  if (artifacts.ir.entry === null) throw new Error("Add fn main() to run this module in the browser.");
  const module = await WebAssembly.compile(decode(artifacts.wasm));
  const restricted = WebAssembly.Module.imports(module).find(
    item => item.module !== "wasi_snapshot_preview1" || item.name !== "fd_write",
  );
  if (restricted) throw new Error("This program uses a host operation (" + restricted.name + "). Run it with the Goo CLI.");
  const output = new Uint8Array(outputLimit);
  let size = 0;
  const instance = new WebAssembly.Instance(module, {
    wasi_snapshot_preview1: {
      fd_write(fd: number, vectors: number, count: number, written: number) {
        if (fd !== 1 && fd !== 2) return 8;
        const buffer = (instance.exports.memory as WebAssembly.Memory).buffer;
        const memory = new DataView(buffer);
        const start = size;
        for (let i = 0; i < count; i++) {
          const pointer = memory.getUint32(vectors + i * 8, true);
          const length = memory.getUint32(vectors + i * 8 + 4, true);
          if (size + length > output.length) throw new Error("Output exceeded 64 KiB. Try printing fewer values.");
          output.set(new Uint8Array(buffer, pointer, length), size);
          size += length;
        }
        memory.setUint32(written, size - start, true);
        return 0;
      },
    },
  });
  (instance.exports._start as () => void)();
  return new TextDecoder().decode(output.subarray(0, size));
}
