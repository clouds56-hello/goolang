use goolang::{Package, wasm};
#[path = "wasm/files.rs"]
mod files;
#[path = "support/guides.rs"]
mod guides;
use std::{fs, process::Command};
use tempfile::tempdir;

fn binary(src: &str) -> Vec<u8> {
  let pkg = Package::single(src);
  let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let bytes = wasm::emit(&program).unwrap();
  assert_eq!(&bytes[..8], b"\0asm\x01\0\0\0");
  wasmparser::Validator::new().validate_all(&bytes).unwrap();
  bytes
}

fn host(bytes: Vec<u8>, runtime: &str, script: &str) -> String {
  let dir = tempdir().unwrap();
  fs::write(dir.path().join("program.wasm"), &bytes).unwrap();
  let run = Command::new(runtime)
    .args(["-e", script])
    .current_dir(dir.path())
    .output()
    .unwrap();
  assert!(
    run.status.success(),
    "{runtime}: {}",
    String::from_utf8_lossy(&run.stderr)
  );
  String::from_utf8(run.stdout).unwrap()
}

#[test]
fn json_string_processing_is_import_free() {
  let code = binary(
    r#"
    use std::json::{loads, dumps, JsonError};
    pub fn compact(text: str) -> Result<str, JsonError> { dumps(loads(text)!) }
  "#,
  );
  assert!(
    !wasmparser::Parser::new(0)
      .parse_all(&code)
      .any(|part| { matches!(part.unwrap(), wasmparser::Payload::ImportSection(_)) })
  );
}

#[test]
fn exceptions_unwind_recursive_roots_and_float_export_frames() {
  let bytes = binary(include_str!("fixtures/exception_frames.goo"));
  let script = r#"
    const assert = require("node:assert/strict");
    const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"));
    const api = new WebAssembly.Instance(mod).exports;
    assert.equal(api.echo_error(1), 1);
    for (let i = 0; i < 16; i++) {
      assert.equal(api.recover(64, 0), 42);
      assert.throws(() => api.selective(64, 0), WebAssembly.RuntimeError);
      assert.equal(api.recover(4, 2), 10.5);
      api.goo_collect();
      assert.equal(api.goo_live(), 0);
    }
  "#;
  for runtime in ["bun", "node"] {
    assert_eq!(host(bytes.clone(), runtime, script), "");
  }
}

#[test]
fn process_imports_are_independent_and_input_buffers_survive_host_collection() {
  let source = r#"
    use std::env::{args, var};
    fn unused() { args(); }
    pub fn read(n: i32) -> str {
      let key = "key" + str(n);
      var(key).unwrap_or("missing")
    }
  "#;
  let bytes = binary(source);
  let script = r#"
    const assert = require("node:assert/strict");
    const binary = require("node:fs").readFileSync("program.wasm");
    const mod = new WebAssembly.Module(binary);
    assert.deepEqual(WebAssembly.Module.imports(mod), [
      {module: "goo", name: "environment", kind: "function"},
    ]);
    const instance = environment => new WebAssembly.Instance(mod, {goo: {environment}}).exports;
    const values = {key0: "", key1: "abc", key2: "生成".repeat(50000)};
    function text(address) {
      const buffer = api.memory.buffer;
      const length = new DataView(buffer).getUint32(address, true);
      return Buffer.from(buffer, address + 4, length).toString("utf8");
    }
    const api = instance((key, address, capacity) => {
      api.goo_collect();
      const value = values[text(key)];
      if (value === undefined) return -1;
      const data = Buffer.from(value);
      if (address) {
        assert.equal(capacity, data.length);
        new Uint8Array(api.memory.buffer, address, capacity).set(data);
      }
      return data.length;
    });
    for (let i = 0; i < 40; i++) {
      const result = api.read(i % 4);
      api.goo_collect();
      assert.equal(text(result), values["key" + (i % 4)] ?? "missing");
      api.goo_release(result);
      api.goo_collect();
      assert.equal(api.goo_live(), 0);
    }
    for (const invalid of [() => -2, () => 2147483647, (_, out) => out ? 5 : 4]) {
      assert.throws(() => instance(invalid).read(0), WebAssembly.RuntimeError);
    }
  "#;
  for runtime in ["bun", "node"] {
    assert_eq!(host(bytes.clone(), runtime, script), "");
    let only_args = binary("use std::env::args; pub fn count() -> i32 { args().len() }");
    assert_eq!(
      host(
        only_args,
        runtime,
        r#"
        const assert = require("node:assert/strict");
        const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"));
        assert.deepEqual(WebAssembly.Module.imports(mod).map(x => x.name), ["argument"]);
        const api = new WebAssembly.Instance(mod, {goo: {argument: i => i < 2 ? 0 : -1}}).exports;
        assert.equal(api.count(), 2);
        "#,
      ),
      ""
    );
  }
}

#[test]
fn import_free_library_has_callable_exports() {
  let source = r#"
    pub fn fib(n: i32) -> i32 { if n < 2 { n } else { fib(n - 2) + fib(n - 1) } }
    pub fn sum(n: i32) -> i32 {
      let mut total = 0;
      for i in 0..=n { total += i; }
      total
    }
    fn hidden() { println("unused output must not add an import"); }
    pub fn choose(test: bool) -> bool { !test }
    pub fn greet(name: str) -> str { "hello " + name }
    pub fn index(text: str, i: i32) -> str { text[i] }
  "#;
  let output = host(
    binary(source),
    "bun",
    r#"
    const assert = require('node:assert/strict')
    const data = require('node:fs').readFileSync('program.wasm')
    assert(WebAssembly.validate(data))
    const module_ = new WebAssembly.Module(data)
    assert.deepEqual(WebAssembly.Module.imports(module_), [])
    const api = new WebAssembly.Instance(module_).exports
    assert.equal(api._start, undefined)
    assert.equal(api.hidden, undefined)
    assert.equal(api.fib(12), 144)
    assert.equal(api.sum(100), 5050)
    assert.equal(api.choose(42), 0)
    const input = new TextEncoder().encode('海✨')
    const ptr = api.goo_alloc(input.length + 4)
    const view = new DataView(api.memory.buffer)
    view.setUint32(ptr, input.length, true)
    new Uint8Array(api.memory.buffer, ptr + 4, input.length).set(input)
    const read = p => new TextDecoder().decode(new Uint8Array(api.memory.buffer, p+4, view.getUint32(p, true)))
    assert.equal(read(api.index(ptr, 1)), '✨')
    assert.throws(() => api.index(ptr, -1), WebAssembly.RuntimeError)
    assert.throws(() => api.index(ptr, 2), WebAssembly.RuntimeError)
    console.log(read(api.greet(ptr)))
    api.goo_reset()
    assert.equal(api.goo_alloc(4096), ptr)
    api.goo_alloc(100000)
    assert(api.memory.buffer.byteLength >= 131072)
    assert.throws(() => api.goo_alloc(-1), WebAssembly.RuntimeError)
  "#,
  );
  assert_eq!(output, "hello 海✨\n");
}

const WASI: &str = r#"
  const { WASI } = require('node:wasi')
  const wasi = new WASI({version: 'preview1'})
  const bytes = require('node:fs').readFileSync('program.wasm')
  const mod = new WebAssembly.Module(bytes)
  const instance = new WebAssembly.Instance(mod, {wasi_snapshot_preview1: wasi.wasiImport})
  wasi.start(instance)
"#;

#[test]
fn wasi_executes_the_rfc_examples() {
  for (pkg, output) in guides::packages() {
    let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
    let bytes = wasm::emit(&program).unwrap();
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    assert_eq!(host(bytes, "node", WASI), output);
  }
}

#[test]
fn wasi_handles_closures_lists_and_text() {
  let src = r#"
    fn main() {
      let base = -2;
      let xs = [0, 1, 2, 3, 4].append(5).map(x => x + base);
      let sum = xs.filter(x => x % 2 == 0).sum();
      let t = "π" + "🙂";
      assert(t == "π🙂" && t != "xx" && t != "π🙃");
      println(sum, t.len(), t[1], str(-2147483648), true);
    }
  "#;
  assert_eq!(host(binary(src), "node", WASI), "0 2 🙂 -2147483648 true\n");
}

#[test]
fn host_names_are_reserved_for_exports_only() {
  for name in [
    "_start",
    "memory",
    "goo_alloc",
    "goo_reset",
    "goo_collect",
    "goo_live",
    "goo_release",
    "__name__",
  ] {
    let pkg = Package::single(format!("pub fn {name}() {{}}"));
    assert!(
      pkg
        .check()
        .unwrap_err()
        .message
        .contains("reserved host export")
    );
    binary(&format!("fn {name}() {{}}"));
  }
}

#[test]
fn public_constants_are_immutable_globals_with_static_string_storage() {
  let src = include_str!("../rfcs/0006-public-constants.md")
    .split_once("```rust\n")
    .unwrap()
    .1
    .split_once("```")
    .unwrap()
    .0;
  host(
    binary(src),
    "bun",
    r#"
    const assert = require("node:assert/strict")
    const bytes = require("node:fs").readFileSync("program.wasm")
    const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
    assert.equal(api.base, undefined)
    assert.equal(api.LIMIT.value, 42)
    assert.equal(api.READY.value, 1)
    assert.throws(() => { api.LIMIT.value = 0 }, TypeError)
    assert.equal(api.remaining(10), 32)
    api.goo_alloc(100000)
    api.goo_reset()
    const ptr = api.LABEL.value
    const memory = api.memory.buffer
    const size = new DataView(memory).getUint32(ptr, true)
    assert.equal(new TextDecoder().decode(new Uint8Array(memory, ptr + 4, size)), "限度")
  "#,
  );
  let stdout = host(
    binary("pub const only: i32 = -42;"),
    "node",
    r#"
    const bytes = require("node:fs").readFileSync("program.wasm")
    console.log(new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports.only.value)
  "#,
  );
  assert_eq!(stdout, "-42\n");
}

#[test]
fn reject_host_signatures_that_cannot_be_encoded_portably() {
  let params = (0..1000)
    .map(|i| format!("n{i}: i32"))
    .collect::<Vec<_>>()
    .join(",");
  let program = Package::single(format!("pub fn too_wide({params}) {{}}"))
    .check()
    .unwrap();
  assert!(wasm::emit(&program).unwrap_err().contains("too_wide"));
  // Simulate an extreme number of simultaneously live values after reuse.
  let mut program = Package::single("pub fn large() {}").check().unwrap();
  program.functions[0].locals = 50_000;
  assert!(
    wasm::emit(&program)
      .unwrap_err()
      .contains("simultaneous locals")
  );
}

#[test]
fn tracing_reclaims_temporaries_and_retains_host_results() {
  let src = r#"
    struct Entry { words: [str] }

    pub fn remember(n: i32) -> () => str {
      let saved = Entry { words: ["key" + str(n)] };
      () => saved.words[0]
    }

    pub fn invoke(f: () => str) -> str { f() }
    pub fn identity(s: str) -> str { s }
    pub fn churn(n: i32) -> i32 {
      let mut total = 0;
      for i in 0..n {
        let scratch = [str(i), "abc" + str(i)];
        total += scratch[1].len() - scratch[0].len();
      }
      total
    }
    pub fn fail(n: i32) -> i32 { [1, 2, 3][n] }
  "#;
  for engine in ["node", "bun"] {
    host(
      binary(src),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const mod = new WebAssembly.Module(bytes)
      assert.deepEqual(WebAssembly.Module.imports(mod), [])
      const api = new WebAssembly.Instance(mod).exports
      const read = p => {
        const memory = api.memory.buffer
        const n = new DataView(memory).getUint32(p, true)
        return new TextDecoder().decode(new Uint8Array(memory, p + 4, n))
      }
      const fn = api.remember(201)
      api.goo_collect()
      assert.equal(api.goo_live(), 4)
      const size = api.memory.buffer.byteLength
      assert.equal(api.churn(150000), 450000)
      assert(api.memory.buffer.byteLength < size + 1024 * 1024)
      assert(api.goo_live() < 20000)
      api.goo_collect()
      assert.equal(api.goo_live(), 4)
      const result = api.invoke(fn)
      assert.equal(api.identity(result), result)
      api.goo_release(fn)
      assert.equal(api.goo_collect(), 3)
      assert.equal(read(result), "key201")
      api.goo_release(result)
      assert.equal(api.goo_collect(), 0)
      const root = api.goo_alloc(4)
      new DataView(api.memory.buffer).setUint32(root, result, true)
      api.goo_release(result)
      api.goo_collect()
      assert.equal(read(result), "key201")
      new DataView(api.memory.buffer).setUint32(root, 0, true)
      assert.equal(api.goo_collect(), 1)
      assert.equal(api.goo_live(), 0)
      assert.throws(() => api.fail(9), WebAssembly.RuntimeError)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      assert.equal(read(api.invoke(api.remember(42))), "key42")
    "#,
    );
  }
}

#[test]
fn primitive_library_calls_are_portable_and_managed() {
  for engine in ["node", "bun"] {
    host(
      binary(include_str!("fixtures/primitives.goo")),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const mod = new WebAssembly.Module(bytes)
      assert.deepEqual(WebAssembly.Module.imports(mod), [])
      const api = new WebAssembly.Instance(mod).exports
      const view = () => new DataView(api.memory.buffer)
      const data = p => new Uint8Array(api.memory.buffer, p + 4, view().getUint32(p, true))
      const integer = p => {
        const bytes = data(p)
        let n = 0n
        for (let i = bytes.length - 1; i >= 0; i--) n = (n << 8n) | BigInt(bytes[i])
        return BigInt.asIntN(bytes.length * 8, n)
      }
      assert.equal(api.PI.value, Math.PI)
      assert.equal(api.halfway(0.5, 3.0), 1.75)
      assert.equal(api.NOTHING.value, 0)
      assert.equal(api.absent(0), undefined)
      assert.equal(integer(api.BIG.value), 2n ** 100n + 7n)
      assert.equal(integer(api.NEG.value), -(2n ** 100n + 7n))
      const square = api.square(api.NEG.value)
      const sample = api.scale(api.SAMPLE.value, 4.5)
      const wrapped = api.wrap(api.PAYLOAD.value)
      for (let i = 0; i < 12000; i++) assert.equal(api.halfway(i, i+1), i+0.5)
      api.goo_collect()
      assert.equal(api.goo_live(), 3)
      assert.equal(integer(square), (2n ** 100n + 7n) ** 2n)
      assert.equal(view().getFloat64(sample, true), 9)
      assert.equal(view().getFloat64(sample + 8, true), -1.125)
      assert.deepEqual(Array.from(data(wrapped)), [91, 255, 0, 207, 128, 93])
      for (const p of [square, sample, wrapped]) api.goo_release(p)
      assert.equal(api.goo_collect(), 3)
      assert.equal(api.goo_live(), 0)
      assert.throws(() => api.narrow(api.BIG.value), WebAssembly.RuntimeError)
      api.goo_reset()
      assert.throws(() => api.absent(1), WebAssembly.RuntimeError)
      api.goo_reset()
      assert.equal(integer(api.BIG.value), 2n ** 100n + 7n)
      assert.equal(api.halfway(-5.0, 10.0), 2.5)
    "#,
    );
  }
}

#[test]
fn dictionaries_retain_rows_and_accept_unindexed_host_inputs() {
  for runtime in ["bun", "node"] {
    host(
      binary(include_str!("fixtures/collections.goo")),
      runtime,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const words = data => {
        const p = api.goo_alloc(data.length * 4)
        new Int32Array(api.memory.buffer, p, data.length).set(data)
        return p
      }
      const text = p => new TextDecoder().decode(new Uint8Array(api.memory.buffer, p+4, word(p)))
      const d = api.counts(5)
      assert.equal(word(d), 3)
      assert.equal(word(word(d+4)), 5)
      assert.equal(word(word(d+8)), -7)
      api.goo_collect()
      assert.equal(api.goo_live(), 8)
      const chosen = api.select(d, 5)
      assert.equal(text(chosen), "size5")
      api.goo_release(d)
      api.goo_collect()
      assert.equal(api.goo_live(), 1)
      assert.equal(text(chosen), "size5")
      api.goo_release(chosen)
      const mapping = words([2, words([9, 123]), words([-3, 0])])
      assert.equal(api.lookup(mapping, -3), 0)
      assert.equal(api.lookup(mapping, 9), 123)
      const set = api.windows(words([3, -1, 2, 8]))
      assert.deepEqual(Array.from(new Int32Array(api.memory.buffer, set, 4)), [3, 2, 7, 8])
      api.goo_release(set)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      assert.throws(() => api.lookup(mapping, 7), WebAssembly.RuntimeError)
    "#,
    );
  }
}

#[test]
fn views_pin_only_the_original_buffer_and_keep_host_storage_shared() {
  for runtime in ["node", "bun"] {
    host(
      binary(include_str!("fixtures/sequences.goo")),
      runtime,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const words = (p, n) => Array.from(new Int32Array(api.memory.buffer, p, n))
      const raw = p => new Uint8Array(api.memory.buffer, p+4, words(p, 1)[0])
      const range = api.numbers(10, -9, -3)
      assert.deepEqual(words(range, 4), [7, 10, -9, -3])
      assert.equal(api.member(range, -8), 1)
      assert.equal(api.member(range, -9), 0)
      api.goo_release(range)
      assert.equal(api.goo_collect(), 1)
      const first = api.literal()
      const second = api.literal()
      assert.notEqual(first, second)
      raw(first)[0] = 71
      assert.equal(new TextDecoder().decode(raw(second)), "goo")
      api.goo_release(first)
      api.goo_release(second)
      assert.equal(api.goo_collect(), 2)
      const saved = api.label()
      api.goo_collect()
      assert.equal(api.goo_live(), 2)
      const [len, buffer, offset, readonly] = words(saved, 4)
      assert.deepEqual([len, offset, readonly], [3, 2, 0])
      assert.equal(new TextDecoder().decode(raw(buffer)), "labels")
      assert.equal(api.inspect(saved, 0), 98)
      assert.equal(api.inspect(saved, 2), 108)
      api.goo_release(saved)
      assert.equal(api.goo_collect(), 2)
      const data = api.goo_alloc(8)
      new DataView(api.memory.buffer).setUint32(data, 4, true)
      raw(data).set([1, 2, 3, 4])
      const v = api.window(data)
      const copy = api.snapshot(v)
      const patched = api.patch(data, 1, 250)
      assert.deepEqual(Array.from(raw(data)), [1, 2, 3, 4])
      assert.deepEqual(Array.from(raw(patched)), [1, 250, 3, 4])
      raw(data)[1] = 23
      assert.equal(api.inspect(v, 0), 23)
      assert.deepEqual(Array.from(raw(copy)), [2, 3])
      const immutable = api.frozen(copy)
      assert.equal(words(immutable, 4)[3], 1)
      for (const p of [v, copy, patched, immutable]) api.goo_release(p)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
    "#,
    );
  }
}

#[test]
fn split_fields_live_with_their_list_and_release_as_a_group() {
  let program = binary(include_str!("fixtures/text.goo"));
  for engine in ["bun", "node"] {
    host(
      program.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const mod = new WebAssembly.Module(bytes)
      assert.deepEqual(WebAssembly.Module.imports(mod), [])
      const api = new WebAssembly.Instance(mod).exports
      const word = p => new DataView(api.memory.buffer).getUint32(p, true)
      const entry = (p, i) => word(p + 4 + 4 * i)
      const data = p => Buffer.from(api.memory.buffer, p + 4, word(p))
      const labels = api.labels(20000)
      api.goo_collect()
      assert.equal(api.goo_live(), 20002)
      assert.equal(word(labels), 20001)
      const joined = api.concatenate(labels)
      api.goo_collect()
      assert.equal(api.goo_live(), 20003)
      assert.equal(data(entry(labels, 19999)).toString(), "海🍐")
      assert.equal(data(entry(labels, 20000)).toString(), "fin")
      assert.equal(data(joined).toString(), "海🍐-".repeat(20000) + "fin")
      api.goo_release(labels)
      assert.equal(api.goo_collect(), 20002)
      api.goo_release(joined)
      assert.equal(api.goo_collect(), 1)
      const input = api.goo_alloc(12)
      new DataView(api.memory.buffer).setUint32(input, 5, true)
      data(input).set([97, 98, 0, 255, 0])
      const parts = api.fields(input)
      const result = api.merge(parts)
      const updated = api.update(input)
      api.goo_collect()
      assert.deepEqual(Array.from(data(result)), [97, 98, 255, 255, 255])
      assert.equal(data(updated).toString("hex"), "f09f909f00ff00")
      assert.equal(data(input).toString("hex"), "616200ff00")
      api.goo_release(parts)
      api.goo_release(updated)
      api.goo_release(result)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn partition_tuples_trace_all_fields_after_view_and_host_changes() {
  let program = binary(include_str!("fixtures/text.goo"));
  for engine in ["bun", "node"] {
    host(
      program.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getUint32(p, true)
      const data = p => Buffer.from(api.memory.buffer, p + 4, word(p))
      const make = raw => {
        const p = api.goo_alloc(raw.length + 4)
        new DataView(api.memory.buffer).setUint32(p, raw.length, true)
        data(p).set(Buffer.from(raw))
        return p
      }
      const triple = p => [0, 4, 8].map(i => data(word(p + i)).toString())
      const list = p => Array.from({length: word(p)}, (_, i) => data(word(p + 4 + 4 * i)).toString())
      const input = make("k=1=2\r\n")
      const sep = make("=")
      const p = api.view(input)
      const q = api.view(sep)
      const first = api.separate(input, q)
      const last = api.tail(p, sep)
      const lines = api.lines(p, 1)
      const right = api.right(input)
      data(sep)[0] = 42
      const missing = api.tail(p, sep)
      data(input).fill(0)
      api.goo_release(p)
      api.goo_release(q)
      const records = api.records(6000)
      api.goo_collect()
      assert.deepEqual(triple(first), ["k", "=", "1=2\r\n"])
      assert.deepEqual(triple(last), ["k=1", "=", "2\r\n"])
      assert.deepEqual(triple(missing), ["", "", "k=1=2\r\n"])
      assert.deepEqual(list(lines), ["k=1=2\r\n"])
      assert.deepEqual(list(right), ["k=1", "2\r\n"])
      for (const value of [first, last, missing, lines, right]) api.goo_release(value)
      api.goo_collect()
      assert.equal(api.goo_live(), 24001)
      assert.equal(word(records), 6000)
      for (let i = 0; i < 6000; i++)
        assert.deepEqual(triple(word(records + 4 + 4 * i)), ["name", "=", "pear"])
      api.goo_release(records)
      assert.equal(api.goo_collect(), 24001)
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn growing_comprehensions_keep_values_rooted_and_allocate_for_accepted_rows() {
  let program = binary(include_str!("fixtures/comprehensions.goo"));
  for engine in ["bun", "node"] {
    host(
      program.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const mod = new WebAssembly.Module(bytes)
      assert.deepEqual(WebAssembly.Module.imports(mod), [])
      const api = new WebAssembly.Instance(mod).exports
      const word = p => new DataView(api.memory.buffer).getUint32(p, true)
      const entry = (p, i) => word(p + 4 + i * 4)
      const read = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const before = api.memory.buffer.byteLength
      const small = api.sparse(2000000)
      assert(api.memory.buffer.byteLength < before + 1024 * 1024)
      assert.equal(word(small), 4)
      assert.equal(entry(small, 3), 1500000)
      api.goo_release(small)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const n of [0, 1, 2, 3, 4, 7, 8, 31, 32, 16383, 16384, 16385]) {
        const list = api.labels(n)
        api.goo_collect()
        assert.equal(word(list), n)
        assert.equal(api.goo_live(), n + 1)
        for (const i of [0, n >> 1, n - 1]) {
          if (n > 0) assert.equal(read(entry(list, i)), "slot" + i + "🍵")
        }
        api.goo_release(list)
        api.goo_collect()
        assert.equal(api.goo_live(), 0)
      }
      const functions = api.callbacks(20000)
      api.goo_collect()
      for (const i of [0, 1, 7, 8191, 8192, 19999]) {
        assert.equal(api.invoke(entry(functions, i)), i)
      }
      api.goo_release(functions)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn structured_helpers_keep_host_layouts_and_render_only_active_payloads() {
  let program = binary(include_str!("fixtures/structured.goo"));
  for engine in ["bun", "node"] {
    host(
      program.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const mod = new WebAssembly.Module(bytes)
      assert.deepEqual(WebAssembly.Module.imports(mod), [])
      const api = new WebAssembly.Instance(mod).exports
      const word = p => new DataView(api.memory.buffer).getUint32(p, true)
      const read = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const a = api.issue(3)
      const b = api.issue(3)
      const missing = api.issue(0)
      assert.notEqual(a, b)
      assert.equal(word(a), 1)
      assert.equal(word(missing), 0)
      const record = word(a + 4)
      assert.equal(read(word(record)), "梨")
      assert.equal(word(record + 4), 3)
      assert.equal(api.same(a, b), 1)
      assert.equal(api.same(a, missing), 0)
      const detail = api.describe(a)
      const empty = api.describe(missing)
      const left = api.left(20000, word(record))
      const right = api.right(word(record), 20000)
      for (const p of [a, b, missing]) api.goo_release(p)
      api.goo_collect()
      assert.equal(read(detail), 'Reply::Ready(Ticket { title: "梨", count: 3 })')
      assert.equal(read(empty), "Reply::Missing")
      assert.equal(read(left), "梨")
      assert.equal(read(right), "梨!")
      for (const p of [detail, empty, left, right]) api.goo_release(p)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const invalid = api.goo_alloc(4)
      new DataView(api.memory.buffer).setUint32(invalid, 2, true)
      assert.throws(() => api.describe(invalid), WebAssembly.RuntimeError)
      "#,
    );
  }
}

#[test]
fn direct_traversals_use_bounded_storage_and_saved_rows_survive_collection() {
  let program = binary(include_str!("fixtures/traversal.goo"));
  for engine in ["bun", "node"] {
    host(
      program.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getUint32(p, true)
      const read = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const before = api.memory.buffer.byteLength
      for (const n of [0, 1, 100000, 200000]) {
        assert.equal(api.limited(n), n)
        // Only the two compact ranges are allocated, regardless of row count.
        assert.equal(api.goo_live(), 2)
        assert.equal(api.goo_collect(), 2)
        assert.equal(api.goo_live(), 0)
      }
      assert(api.memory.buffer.byteLength < before + 16 * 1024 * 1024)
      const labels = api.labels(10000)
      api.goo_collect()
      assert.equal(word(labels), 20000)
      assert.equal(api.goo_live(), 60001)
      for (const i of [0, 1, 2, 3049, 19999]) {
        const row = word(labels + 4 + 4 * i)
        const pair = word(row + 4)
        assert.equal(word(row), i + 1)
        assert.equal(read(word(pair)), i % 2 ? "🌙" : "茶")
        assert.equal(word(pair + 4), i)
      }
      api.goo_release(labels)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

fn check_characters(script: &str) {
  let program = binary(include_str!("fixtures/characters.goo"));
  let setup = r#"
    const assert = require("node:assert/strict")
    const bytes = require("node:fs").readFileSync("program.wasm")
    const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
    const view = () => new DataView(api.memory.buffer)
    const read = p => Buffer.from(api.memory.buffer, p + 4, view().getUint32(p, true))
    function input(data) {
      const p = api.goo_alloc(4 + data.length)
      view().setUint32(p, data.length, true)
      read(p).set(data)
      return p
    }
  "#;
  for engine in ["bun", "node"] {
    host(program.clone(), engine, &format!("{setup}\n{script}"));
  }
}

#[test]
fn exported_characters_round_trip_utf8_and_reject_non_scalars() {
  check_characters(
    r#"
    for (const n of [0, 1, 127, 128, 0xd7ff, 0xe000, 0xffff, 0x10000, 0x1f319, 0x10ffff]) {
      const p = api.character(n)
      api.goo_collect()
      assert.equal(read(p).toString(), String.fromCodePoint(n))
      assert.equal(api.code_point(p), n)
      api.goo_release(p)
    }
    api.goo_collect()
    assert.equal(api.goo_live(), 0)
    for (let n = 0; n < 256; n++) {
      const p = input([n])
      assert.equal(api.octet(p), n)
      assert.equal(api.from_array(p), n)
    }
    for (const n of [-1, 0xd800, 0xdfff, 0x110000, 2147483647]) {
      assert.throws(() => api.character(n), WebAssembly.RuntimeError)
    }
    for (const data of [[], [97, 98], [0xed, 0xa0, 0x80], [0xff]]) {
      assert.throws(() => api.code_point(input(data)), WebAssembly.RuntimeError)
    }
    assert.throws(() => api.octet(input([195, 169])), WebAssembly.RuntimeError)
    "#,
  );
}

#[test]
fn wasm_case_functions_keep_utf8_and_byte_sequences_separate() {
  check_characters(
    r#"
    const text = input(Buffer.from("Straße İ ΟΣ \u1c89Σ AΣ\u1c8a"))
    const caps = api.capitals(text)
    const small = api.small(text)
    api.goo_collect()
    assert.equal(read(caps).toString(), "STRASSE İ ΟΣ \u1c89Σ AΣ\u1c89")
    assert.equal(read(small).toString(), "straße i\u0307 ος \u1c8aς aσ\u1c8a")
    const data = input([71, 111, 79, 0, 255])
    const upper = api.raw_caps(data)
    const lower = api.array_small(data)
    assert.deepEqual([...read(data)], [71, 111, 79, 0, 255])
    read(data)[0] = 0
    api.goo_collect()
    assert.deepEqual([...read(upper)], [71, 79, 79, 0, 255])
    assert.deepEqual([...read(lower)], [103, 111, 111, 0, 255])
    "#,
  );
}

#[test]
fn unicode_tables_are_linked_only_for_reachable_dynamic_text_conversions() {
  let binary_only = "pub fn edit(data: bytes) -> bytes { data.lower() }";
  let small = binary(binary_only);
  let unused = "fn unused(s: str) -> str { s.upper() }";
  let folded = r#"const LABEL: str = "ΟΣ".lower();"#;
  assert_eq!(small, binary(&format!("{binary_only} {unused} {folded}")));
  let large = binary("pub fn edit(data: str) -> str { data.lower() }");
  assert!(large.len() > small.len() + 8192);
  let ascii = "pub fn spaces(s: str) -> bool { s.isspace() || s.isascii() }";
  let only_bytes = "pub fn number(s: memoryview) -> bool { s.isdigit() }";
  let folded = r#"
    const LABEL: bool = "茶".isalpha() && "海2".isidentifier();
    fn unused(s: str) -> bool { s.isnumeric() || s.isidentifier() }
  "#;
  let plain = binary(ascii);
  assert_eq!(plain, binary(&format!("{ascii} {folded}")));
  let letters = binary("pub fn letters(s: str) -> bool { s.isalpha() }");
  assert!(letters.len() > plain.len() + 8192);
  assert!(letters.len() > binary(only_bytes).len() + 8192);
  let names = binary("pub fn names(s: str) -> bool { s.isidentifier() }");
  assert!(names.len() > plain.len() + 8192);
}

#[test]
fn byte_extrema_and_copies_stay_inside_unaligned_host_slices() {
  let source = concat!(
    include_str!("fixtures/ordering.goo"),
    "\npub fn part(data: bytes, start: i32, end: i32) -> bytes { data[start..end] }\n"
  );
  let code = binary(source);
  let script = r#"
    const assert = require("node:assert/strict");
    const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"));
    const api = new WebAssembly.Instance(mod).exports;
    const word = p => new DataView(api.memory.buffer).getUint32(p, true);
    const put = (p, n) => new DataView(api.memory.buffer).setUint32(p, n, true);
    const pair = result => {
      api.goo_collect();
      const value = p => word(p) === 1 ? null : word(p + 4);
      const bounds = [value(word(result)), value(word(result + 4))];
      api.goo_release(result);
      return bounds;
    };
    const n = 4 * 1024 * 1024;
    const view = api.goo_alloc(16);
    const owner = api.goo_alloc(4 + n);
    put(owner, n);
    const raw = new Uint8Array(api.memory.buffer, owner + 4, n);
    raw.fill(30);
    raw[0] = 0;
    raw[n - 1] = 255;
    raw[8192] = 7;
    raw[n - 2] = 223;
    put(view, n - 2);
    put(view + 4, owner);
    put(view + 8, 1);
    put(view + 12, 1);
    const before = api.memory.buffer.byteLength;
    assert.deepEqual(pair(api.view_bounds(view)), [7, 223]);
    assert.deepEqual(pair(api.byte_bounds(owner)), [0, 255]);
    put(view, 0);
    assert.deepEqual(pair(api.view_bounds(view)), [null, null]);
    assert.ok(api.memory.buffer.byteLength - before <= 4 * 65536);

    // Exercise every starting and ending alignment, including zero length.
    const tail = new Uint8Array(api.memory.buffer, owner + 4 + n - 32, 32);
    for (let i = 0; i < 32; i++) tail[i] = i + 1;
    for (let i = 0; i <= 32; i++) {
      for (let j = i; j <= 32; j++) {
        const saved = api.part(owner, n - 32 + i, n - 32 + j);
        api.goo_collect();
        assert.equal(word(saved), j - i);
        const data = new Uint8Array(api.memory.buffer, saved + 4, (j - i + 3) & ~3);
        for (let k = 0; k < data.length; k++) {
          assert.equal(data[k], k < j - i ? i + k + 1 : 0);
        }
        api.goo_release(saved);
      }
    }
    put(view, n);
    assert.throws(() => api.view_bounds(view), WebAssembly.RuntimeError);
  "#;
  for runtime in ["bun", "node"] {
    assert_eq!(host(code.clone(), runtime, script), "");
  }
}

#[test]
fn extrema_keep_only_the_winner_reachable_after_a_large_traversal() {
  let binary = binary(include_str!("fixtures/ordering.goo"));
  for engine in ["bun", "node"] {
    host(
      binary.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const payload = p => {
        assert.equal(word(p), 0)
        return word(p + 4)
      }
      const begin = api.memory.buffer.byteLength
      const best = api.best_letter(100000)
      api.goo_collect()
      const row = payload(best)
      assert.equal(word(row), 16)
      const text = word(row + 4)
      assert.equal(Buffer.from(api.memory.buffer, text + 4, word(text)).toString(), "🌙")
      assert.equal(api.goo_live(), 3)
      assert(api.memory.buffer.byteLength - begin < 16 * 1024 * 1024)
      api.goo_release(best)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const huge = api.bounds(2147483647)
      assert.equal(payload(word(huge)), 0)
      assert.equal(payload(word(huge + 4)), 2147483646)
      const empty = api.bounds(0)
      assert.equal(word(word(empty)), 1)
      assert.equal(word(word(empty + 4)), 1)
      "#,
    );
  }
}

#[test]
fn stable_sorts_preserve_large_rows_and_bound_shared_key_storage() {
  let binary = binary(include_str!("fixtures/ordering.goo"));
  for engine in ["bun", "node"] {
    host(
      binary.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const start = api.memory.buffer.byteLength
      const n = 20000
      const common = api.shared_keys(n)
      api.goo_collect()
      assert.equal(word(common), n)
      assert.equal(api.goo_live(), 1)
      for (let i = 0; i < n; i++) {
        assert.equal(word(common + 4 + 4*i), i < n/2 ? i*2 + 1 : (i - n/2)*2)
      }
      assert(api.memory.buffer.byteLength - start < 16*1024*1024)
      api.goo_release(common)
      api.goo_collect()
      const values = Array.from({length: n}, (_, i) => (i*37 + Math.floor(i/97)) % 41 - 20)
      const input = api.goo_alloc(4 + 4*n)
      new Int32Array(api.memory.buffer, input, n+1).set([n, ...values])
      // A large host allocation is itself pinned until the next reset.
      api.goo_collect()
      const roots = api.goo_live()
      for (const reverse of [0, 1]) {
        const ordered = api.ranked(input, reverse)
        api.goo_collect()
        assert.equal(word(ordered), n)
        assert.equal(api.goo_live(), roots + n + 1)
        const expected = values.map((x, i) => [i, x])
        expected.sort((a, b) => reverse ? b[1] - a[1] : a[1] - b[1])
        for (let i = 0; i < n; i++) {
          const row = word(ordered + 4 + 4*i)
          assert.equal(word(row), expected[i][0])
          assert.equal(word(row + 4), expected[i][1])
          assert.equal(word(input + 4 + 4*i), values[i])
        }
        api.goo_release(ordered)
        api.goo_collect()
        assert.equal(api.goo_live(), roots)
      }
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn reversed_loops_stream_ranges_and_keep_only_retained_scalars() {
  let binary = binary(include_str!("fixtures/ordering.goo"));
  for engine in ["bun", "node"] {
    host(
      binary.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const start = api.memory.buffer.byteLength
      for (const n of [0, 1, 70000]) assert.equal(api.from_end(n), 2147483646 - n)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      assert(api.memory.buffer.byteLength - start < 1024 * 1024)
      const n = 25000
      const xs = api.backwards(n)
      api.goo_collect()
      assert.equal(word(xs), 4 * n)
      assert.equal(api.goo_live(), 4 * n + 1)
      const chars = [..."🌙海éA"]
      for (let i = 0; i < 4 * n; i++) {
        assert.equal(text(word(xs + 4 + 4 * i)), chars[i % 4])
      }
      api.goo_release(xs)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn direct_queries_limit_allocation_to_outputs_and_survive_collection() {
  let binary = binary(include_str!("fixtures/traversal.goo"));
  for engine in ["bun", "node"] {
    host(
      binary.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const pair = p => [word(p), word(p + 4)]
      const start = api.memory.buffer.byteLength
      for (const n of [0, 1, 20, 2147483647]) {
        assert.equal(api.row_count(n), n)
        assert.equal(api.found(n), n > 0 ? 1 : 0)
        for (const i of [-2147483648, -1, 0, 1, n >> 1, n - 1, n, 2147483647]) {
          const result = api.try_pair(n, i)
          api.goo_collect()
          if (i >= 0 && i < n) {
            const expected = [i, n - i - 1]
            assert.equal(word(result), 0)
            assert.deepEqual(pair(word(result + 4)), expected)
            assert.deepEqual(pair(api.pair_at(n, i)), expected)
          } else {
            assert.equal(word(result), 1)
            assert.throws(() => api.pair_at(n, i), WebAssembly.RuntimeError)
          }
          api.goo_reset()
        }
      }
      const xs = api.multiples(250000)
      api.goo_collect()
      assert.deepEqual([0, 1, 2, 3].map(i => word(xs + 4 * i)), [3, 200000, 100000, 0])
      assert.equal(api.goo_live(), 1)
      assert(api.memory.buffer.byteLength - start < 1024 * 1024)
      api.goo_release(xs)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn compact_range_totals_survive_collection_in_both_directions() {
  let bytes = binary(include_str!("fixtures/reductions.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const view = () => new DataView(api.memory.buffer)
      const word = p => view().getInt32(p, true)
      const integer = p => {
        let n = 0n
        const bits = word(p) * 8
        for (let i = word(p) - 1; i >= 0; i--) n = n * 256n + BigInt(view().getUint8(p + 4 + i))
        return BigInt.asIntN(bits, n)
      }
      const start = api.memory.buffer.byteLength
      const n = 2147483647
      const xs = api.stats(0, n, 1)
      const ys = api.stats(-2147483648, n, 3)
      const wide = api.wide(n)
      api.goo_collect()
      assert.deepEqual([word(xs), word(xs+4), word(xs+8)], [1, 0, 1073741825])
      assert.deepEqual([word(ys), word(ys+4), word(ys+8)], [1, 1, 1431655766])
      assert.equal(integer(word(xs + 12)), 2305843005992468481n)
      assert.equal(integer(word(ys + 12)), -2863311530n)
      assert.equal(integer(wide), 2305843005992468482n)
      assert(api.memory.buffer.byteLength - start < 1024 * 1024)
      for (const ptr of [xs, ys, wide]) api.goo_release(ptr)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn list_patterns_retain_the_middle_and_release_unused_elements() {
  let bytes = binary(include_str!("fixtures/list_patterns.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const start = api.memory.buffer.byteLength
      for (const n of [0, 1, 2, 250000, 2147483647]) {
        assert.equal(api.span(n), n < 2 ? -1 : (2 * (n - 1)) | 0)
      }
      assert(api.memory.buffer.byteLength - start < 1024 * 1024)
      for (const data of [[], [1], [1, 2], [1, 2, 3, -4, 5]]) {
        const input = api.goo_alloc(4 + 4 * data.length)
        new Int32Array(api.memory.buffer, input, data.length + 1).set([data.length, ...data])
        const result = api.middle(input)
        api.goo_collect()
        assert.equal(word(result), data.length < 2 ? 1 : 0)
        if (data.length >= 2) {
          const middle = word(result + 4)
          assert.equal(word(middle), data.length - 2)
          for (let i = 1; i < data.length - 1; i++) {
            assert.equal(word(middle + 4 * i), data[i])
          }
        }
        api.goo_reset()
      }
      const n = 20000
      const names = api.names(n)
      api.goo_collect()
      assert.equal(word(names), n - 2)
      assert.equal(api.goo_live(), n - 1)
      for (let i = 1; i < n - 1; i++) {
        assert.equal(text(word(names + 4 * i)), "item" + i)
      }
      api.goo_release(names)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const numbered = api.numbered(n)
      api.goo_collect()
      assert.equal(word(numbered), n - 2)
      assert.equal(api.goo_live(), n - 1)
      for (let i = 1; i < n - 1; i++) {
        const pair = word(numbered + 4 * i)
        assert.equal(word(pair), n - i)
        assert.equal(word(pair + 4), n - i - 1)
      }
      api.goo_release(numbered)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn range_windows_stay_compact_and_materialize_only_retained_rows() {
  let bytes = binary(include_str!("fixtures/windows.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const words = (p, count) => Array.from({length: count}, (_, i) => word(p + 4*i))
      const start = api.memory.buffer.byteLength
      const n = 2147483647
      const first = api.section(0, n, 1, 1, n)
      const other = api.section(n, -2147483648, -2147483648, 1, 2)
      const values = api.measure(first, 0, n)
      const page = api.page(n - 2, n)
      api.goo_collect()
      assert.deepEqual(words(first, 4), [n - 1, 1, n, 1])
      assert.deepEqual(words(other, 4), [1, -1, -2147483648, -2147483648])
      const [ends, limits, sum, total, any, all] = words(values, 6)
      const options = p => words(p, 2).map(item => words(item, 2))
      assert.deepEqual(options(ends), [[0, n - 1], [0, 1]])
      assert.deepEqual(options(limits), [[0, 1], [0, n - 1]])
      assert.deepEqual([sum, any, all], [1073741825, 1, 1])
      assert.equal(word(total), 8)
      assert.equal(new DataView(api.memory.buffer).getBigInt64(total + 4, true), 2305843005992468481n)
      assert.equal(word(page), 2)
      assert.deepEqual(words(page + 4, 2).map(p => words(p, 2)), [[2, 1], [1, 0]])
      assert(api.memory.buffer.byteLength - start < 1024 * 1024)
      for (const p of [first, other, values, page]) api.goo_release(p)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const count = 20000
      const labels = api.captions(count)
      api.goo_collect()
      assert.equal(word(labels), 2 * count)
      assert.equal(api.goo_live(), 4 * count + 1)
      const chars = [..."Aé海🌙"]
      for (let i = 0; i < 2 * count; i++) {
        const pair = word(labels + 4 + 4*i)
        assert.equal(word(pair), i + 2)
        assert.equal(text(word(pair + 4)), chars[(3 * count - 2 - i) % 4])
      }
      api.goo_release(labels)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn retained_outcomes_trace_only_the_selected_payload() {
  let bytes = binary(include_str!("fixtures/outcomes.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const n = 20000
      const items = api.descriptions(n)
      api.goo_collect()
      assert.equal(word(items), n)
      assert.equal(api.goo_live(), 2*n + 1)
      for (let i = 0; i < n; i++) {
        const result = word(items + 4 + 4*i)
        assert.equal(word(result), i % 2)
        assert.equal(text(word(result + 4)), (i % 2 ? "missing" : "ok") + i)
      }
      api.goo_release(items)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const reports = api.reports(n)
      api.goo_collect()
      assert.equal(word(reports), n)
      let successes = 0
      for (let i = 0; i < n; i++) {
        const result = word(reports + 4 + 4*i)
        const missing = i % 2 || i % 3 === 0
        if (missing || i % 5 === 0) {
          assert.equal(word(result), 1)
          assert.equal(word(result + 4), missing ? -7 : -4)
        } else {
          assert.equal(word(result), 0)
          assert.equal(text(word(result + 4)), "ok" + i + "!")
          successes++
        }
      }
      assert.equal(api.goo_live(), n + successes + 1)
      api.goo_release(reports)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn direct_searches_stay_bounded_and_trace_only_kept_rows() {
  let bytes = binary(include_str!("fixtures/search.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const start = api.memory.buffer.byteLength
      const n = 2147483647
      const found = api.locate(n, 2, n - 6)
      api.goo_collect()
      const value = ptr => {
        assert.equal(word(ptr), 0)
        return word(ptr + 4)
      }
      const row = value(word(found))
      assert.deepEqual([word(row), word(row + 4)], [n - 5, n - 6])
      assert.equal(value(word(found + 4)), 3)
      assert.equal(value(word(found + 8)), n - 6)
      assert(api.memory.buffer.byteLength - start < 1024 * 1024)
      api.goo_release(found)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const [size, step] of [[0, 1], [60000, 3], [120000, 10000]]) {
        const items = api.captions(size, step)
        const count = size / step
        api.goo_collect()
        assert.equal(word(items), count)
        assert.equal(api.goo_live(), 2*count + 1)
        for (let i = 0; i < count; i++) {
          const pair = word(items + 4 + i*4)
          assert.equal(word(pair), i*step)
          assert.equal(text(word(pair + 4)), "row" + i*step)
        }
        api.goo_release(items)
        api.goo_collect()
        assert.equal(api.goo_live(), 0)
      }
      "#,
    );
  }
}

#[test]
fn named_calls_inside_exports_preserve_positional_arguments_and_roots() {
  let bytes = binary(include_str!("fixtures/named.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      for (let a = 0; a < 6; a++) {
        for (let b = 0; b < 6; b++) {
          for (let c = 0; c < 6; c++) {
            assert.equal(api.pack(a, b, c), 100*a + 10*b + c)
            assert.equal(api.rewire(a, b, c), 100*b + 10*c + a)
          }
        }
      }
      const n = 20000
      const items = api.labels(n, 30)
      api.goo_collect()
      assert.equal(word(items), n)
      assert.equal(api.goo_live(), 2*n + 1)
      for (let i = 0; i < n; i++) {
        const row = word(items + 4 + i*4)
        assert.equal(word(row), i)
        assert.equal(text(word(row + 4)), (30 + i) + " row" + i)
      }
      api.goo_release(items)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn default_initializers_keep_host_arity_and_allocate_independent_managed_values() {
  let bytes = binary(include_str!("fixtures/defaults.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r##"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const data = p => Buffer.from(api.memory.buffer, p + 4, word(p))
      assert.equal(api.entries.length, 3)
      assert.equal(api.recent.length, 1)
      const a = api.fresh()
      const b = api.fresh()
      assert.notEqual(a, b)
      data(a)[1] = 65
      const n = 20000
      const rows = api.recent(n)
      api.goo_collect()
      assert.equal(data(a).toString(), "gAo")
      assert.equal(data(b).toString(), "goo")
      assert.equal(word(rows), n)
      assert.equal(api.goo_live(), 2*n + 3)
      for (let j = 0; j < n; j++) {
        const row = word(rows + 4 + j*4)
        const i = 10 + j*3
        assert.equal(word(row), i)
        assert.equal(data(word(row + 4)).toString(), "#" + i + "/" + 2*i)
      }
      for (const p of [a, b, rows]) api.goo_release(p)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "##,
    );
  }
}

#[test]
fn fallible_operations_keep_the_result_and_release_abandoned_prefixes() {
  let bytes = binary(include_str!("fixtures/fallible.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const check_error = (result, i, value) => {
        api.goo_collect()
        assert.equal(word(result), 1)
        const pair = word(result + 4)
        assert.equal(word(pair), i)
        assert.equal(text(word(pair + 4)), "stop" + value)
        assert.equal(api.goo_live(), 3)
        api.goo_release(result)
        api.goo_collect()
        assert.equal(api.goo_live(), 0)
      }
      const before = api.memory.buffer.byteLength
      const n = 2147483647
      check_error(api.labels(n, 4), 4, 4)
      check_error(api.total(n, 3), 3, n - 4)
      assert(api.memory.buffer.byteLength - before < 1024 * 1024)
      check_error(api.labels(20001, 20000), 20000, 20000)
      const rows = api.labels(20000, -1)
      api.goo_collect()
      assert.equal(word(rows), 0)
      const items = word(rows + 4)
      assert.equal(word(items), 20000)
      assert.equal(api.goo_live(), 40002)
      for (let i = 0; i < 20000; i++) {
        const pair = word(items + 4 + 4*i)
        assert.equal(word(pair), i)
        assert.equal(text(word(pair + 4)), "item" + i)
      }
      api.goo_release(rows)
      for (const stop of [-1, 0, 32767]) {
        const result = api.collect_rows(32768, stop)
        api.goo_collect()
        assert.equal(word(result), stop < 0 ? 0 : 1)
        assert.equal(api.goo_live(), stop < 0 ? 2 : 1)
        if (stop < 0) {
          const list = word(result + 4)
          assert.equal(word(list), 32768)
          for (let i = 0; i < 32768; i++) assert.equal(word(list + 4 + 4*i), i)
        }
        api.goo_release(result)
        api.goo_collect()
        assert.equal(api.goo_live(), 0)
      }
      "#,
    );
  }
}

#[test]
fn selected_callbacks_keep_block_and_iteration_captures_after_collection() {
  let bytes = binary(include_str!("fixtures/callbacks.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const forward = api.steps(20000, 10, 0)
      const backward = api.steps(20000, -5, 1)
      api.goo_collect()
      for (let i = 0; i < 20000; i++) {
        assert.equal(api.compute(forward, i, 3 * i), 11 + 4 * i)
        assert.equal(api.compute(backward, i, 3 * i), -4 - 2 * i)
      }
      api.goo_release(forward)
      api.goo_collect()
      assert.equal(api.compute(backward, 19000, 17), 18979)
      api.goo_release(backward)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const projected = api.projected(12000, 9)
      api.goo_collect()
      // Only the output list, its closures and their captured lists survive.
      assert.equal(api.goo_live(), 24001)
      for (let i = 0; i < 12000; i++) {
        assert.equal(api.compute(projected, i, i), 5 * i + 9)
      }
      api.goo_release(projected)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const steps = api.bound_steps(12000, 7)
      api.goo_collect()
      // Each closure retains one enum value and its nested list.
      assert.equal(api.goo_live(), 36001)
      for (let i = 0; i < 12000; i++) {
        assert.equal(api.compute(steps, i, i), i % 2 === 0 ? 2 * i + 7 : -7)
      }
      api.goo_release(steps)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const operations = api.prelude_steps(12000)
      api.goo_collect()
      for (let i = 0; i < 12000; i++) {
        const count = i.toString(2).split("1").length - 1
        assert.equal(api.compute(operations, i, i), i % 2 === 0 ? count : 32 - Math.clz32(i))
      }
      api.goo_release(operations)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const decoders = api.decoders(12000)
      api.goo_collect()
      for (let i = 0; i < 12000; i++) {
        assert.equal(api.unpack(decoders, i), i % 2 === 0 ? 65 : 52)
      }
      api.goo_release(decoders)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn updated_records_preserve_shared_rows_and_buffer_snapshots() {
  let bytes = binary(include_str!("fixtures/record_updates.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const source = api.make(20000)
      const same = api.keep(source)
      assert.equal(same, source)
      api.goo_release(source)
      api.goo_collect()
      const live = api.goo_live()
      assert(live >= 40000)
      const version = api.advance(same, 100000)
      assert.equal(word(same), 0)
      assert.equal(word(version), 100000)
      for (const offset of [4, 8, 12]) assert.equal(word(same + offset), word(version + offset))
      api.goo_release(same)
      api.goo_collect()
      assert.equal(api.goo_live(), live)
      const edited = api.edit(version)
      assert.equal(text(word(version + 12)), "abc")
      assert.equal(text(word(edited + 12)), "aZc")
      assert.equal(word(edited + 8), word(version + 8))
      api.goo_release(version)
      api.goo_collect()
      assert.equal(word(edited), 100000)
      assert.equal(text(word(edited + 4)), "20000 rows")
      const items = word(edited + 8)
      assert.equal(word(items), 20000)
      for (let i = 0; i < 20000; i++) {
        const row = word(items + 4 + 4*i)
        assert.equal(word(row), i)
        assert.equal(text(word(row + 4)), "row" + i)
      }
      api.goo_release(edited)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn list_operators_copy_slots_and_keep_shared_rows_after_collection() {
  let bytes = binary(include_str!("fixtures/list_ops.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const sample = api.sample(10)
      const pointers = [0, 1, 2].map(i => word(sample + 4 + 4*i))
      const cycle = api.repeat(sample, 100001)
      const combined = api.combine(cycle, sample)
      assert.equal(word(sample), 3)
      assert.equal(word(cycle), 300003)
      assert.equal(word(combined), 300006)
      api.goo_release(cycle)
      api.goo_release(sample)
      api.goo_collect()
      assert.equal(api.goo_live(), 7)
      for (let i = 0; i < 300006; i++) {
        assert.equal(word(combined + 4 + 4*i), pointers[i % 3])
      }
      for (let i = 0; i < 3; i++) {
        assert.equal(word(pointers[i]), 10 + i)
        assert.equal(text(word(pointers[i] + 4)), "item" + (10 + i))
      }
      api.goo_release(combined)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn private_row_calls_preserve_host_tuples_and_escaping_captures() {
  let bytes = binary(include_str!("fixtures/row_callbacks.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const pair = api.goo_alloc(8)
      new Int32Array(api.memory.buffer, pair, 2).set([17, 25])
      assert.equal(api.score(pair), 42)
      assert.equal(api.middle(1, 2, 3, 4), 4321)
      const n = 1000000
      assert.equal(api.reduce(n, 7), n * (n + 6) | 0)
      const values = api.delayed(20000, 13)
      api.goo_collect()
      assert.equal(api.goo_live(), 20001)
      for (let i = 0; i < 20000; i++) {
        assert.equal(api.evaluate(values, i), 3 * i + 13)
      }
      api.goo_release(values)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      assert.equal(api.score(pair), 42)
      "#,
    );
  }
}

#[test]
fn bounded_search_links_with_only_four_operand_calls() {
  let bytes = binary(
    r#"
    pub fn where_found() -> i32 { "梨🍎🍏".index("🍎", 1, 2) }
    pub fn missing() -> bool { b"raw".endswith(b"", 4, 7) }
    "#,
  );
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"))
      assert.deepEqual(WebAssembly.Module.imports(mod), [])
      const api = new WebAssembly.Instance(mod).exports
      assert.equal(api.where_found(), 1)
      assert.equal(api.missing(), 0)
      assert.equal(api.gc_eval, undefined)
      "#,
    );
  }
}

#[test]
fn bounded_search_and_replacement_keep_host_arity_and_buffer_snapshots() {
  let bytes = binary(include_str!("fixtures/search_bounds.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"))
      const api = new WebAssembly.Instance(mod).exports
      for (const f of [api.locate, api.last, api.edit, api.prefix]) assert.equal(f.length, 4)
      const data = p => {
        const n = new DataView(api.memory.buffer).getUint32(p, true)
        return Buffer.from(api.memory.buffer, p + 4, n)
      }
      const make = text => {
        const bytes = Buffer.from(text)
        const p = api.goo_alloc(bytes.length + 4)
        new DataView(api.memory.buffer).setUint32(p, bytes.length, true)
        data(p).set(bytes)
        return p
      }
      const text = make("北🍐=a;北🍐=b")
      const pat = make("🍐")
      const empty = make("")
      const replacement = make([255, 0])
      assert.equal(api.locate(text, pat, 2, 9), 6)
      assert.equal(api.last(text, pat, -10, -1), 13)
      assert.equal(api.prefix(text, pat, -6, 19), 1)
      assert.equal(api.locate(text, empty, 10, 20), -1)
      const unchanged = api.edit(text, pat, replacement, 0)
      const changed = api.edit(text, pat, replacement, 1)
      data(text).fill(0)
      api.goo_collect()
      assert.equal(data(unchanged).toString(), "北🍐=a;北🍐=b")
      assert.deepEqual(data(changed), Buffer.concat([
        Buffer.from("北"), Buffer.from([255, 0]), Buffer.from("=a;北🍐=b")
      ]))
      api.goo_release(unchanged)
      api.goo_release(changed)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      assert.throws(() => api.last(text, pat, 1, 0), WebAssembly.RuntimeError)
      "#,
    );
  }
}

#[test]
fn searches_on_large_host_buffers_keep_scratch_space_small() {
  let bytes = binary(include_str!("fixtures/search_bounds.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"))
      const api = new WebAssembly.Instance(mod).exports
      const make = (text, padding) => {
        const data = Buffer.from(text)
        const cap = (data.length + 3) & ~3
        const p = api.goo_alloc(cap + 4)
        new DataView(api.memory.buffer).setUint32(p, data.length, true)
        const raw = new Uint8Array(api.memory.buffer, p + 4, cap)
        raw.set(data)
        raw.fill(padding, data.length)
        return p
      }
      const n = 1 << 20
      const tail = "🍐".repeat(n) + "é"
      const text = make("x" + tail, 0x61)
      const full = make(tail, 0x80)
      const pear = make("🍐", 0xff)
      const empty = make("", 0)
      const end = 2147483647
      const before = api.memory.buffer.byteLength
      const live = api.goo_live()
      assert.equal(api.locate(text, pear, 3, 7), 3)
      assert.equal(api.locate(text, pear, -2, -1), n)
      assert.equal(api.locate(text, empty, n + 3, end), -1)
      assert.equal(api.locate(text, full, 1, end), 1)
      assert.equal(api.prefix(text, full, 1, end), 1)
      assert.equal(api.prefix(text, full, 1, 10), 0)
      assert.equal(api.last(text, pear, 0, end), 1 + 4 * (n - 1))
      new Uint8Array(api.memory.buffer)[full + 4 + 4*n + 1] ^= 1
      assert.equal(api.locate(text, full, 1, end), -1)
      assert.equal(api.prefix(text, full, 1, end), 0)
      // Allow a few scratch pages without reserving another 4 MiB.
      assert.ok(api.memory.buffer.byteLength - before <= 4 * 65536)
      api.goo_collect()
      assert.equal(api.goo_live(), live)
      "#,
    );
  }
}

#[test]
fn search_patterns_use_signed_integer_and_tuple_host_layouts() {
  let bytes = binary(include_str!("fixtures/search_patterns.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"))
      assert.deepEqual(WebAssembly.Module.imports(mod), [])
      const api = new WebAssembly.Instance(mod).exports
      const raw = data => {
        const bytes = Buffer.from(data)
        const p = api.goo_alloc(4 + bytes.length)
        new DataView(api.memory.buffer).setUint32(p, bytes.length, true)
        new Uint8Array(api.memory.buffer, p + 4, bytes.length).set(bytes)
        return p
      }
      const tuple = (...values) => {
        const p = api.goo_alloc(4 * values.length)
        new Uint32Array(api.memory.buffer, p, values.length).set(values)
        return p
      }
      const top = 2147483647
      const data = raw([65, 255, 128, 0, 255])
      const view = tuple(2, data, 3, 1)
      const options = tuple(raw("x"), view, raw([128]))
      const text = raw("A茶🍐.goo")
      const prefixes = tuple(raw("!"), raw("茶🍐"))
      const ff = raw([255, 0])
      assert.equal(api.locate(data, 255, 0, top), 1)
      assert.equal(api.last(data, ff, -2, top), 4)
      assert.equal(api.last(data, raw([255, 0, 0]), 0, -1), 1)
      assert.equal(api.frequency(view, ff), 1)
      assert.equal(api.starts(text, prefixes, 1, 3), 1)
      assert.equal(api.starts(text, prefixes, 1, 2), 0)
      assert.equal(api.tail(data, options, 1, top), 1)
      assert.equal(api.tail(data, options, 1, 3), 1)
      assert.equal(api.tail(data, options, 0, 4), 0)
      assert.equal(api.none(data, 0), 0)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      assert.equal(api.tail(data, options, 1, top), 1)
      assert.throws(() => api.locate(data, 256, 10, 0), WebAssembly.RuntimeError)
      for (const value of [[255], [0, 1], [255, 0, 0, 0, 1]]) {
        api.goo_reset()
        assert.throws(() => api.last(raw([]), raw(value), 1, 0), WebAssembly.RuntimeError)
      }
      "#,
    );
  }
}

#[test]
fn collection_traces_large_buffers_without_copying_repeated_references() {
  let bytes = binary(
    r#"
    pub fn wrap(n: i32) -> (i32, [i32]) { (n, [n + 1, n + 2]) }
    pub fn value(pair: (i32, [i32])) -> i32 { pair.0 + pair.1[1] }
    "#,
  );
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"))
      const api = new WebAssembly.Instance(mod).exports
      const n = 1 << 20
      const item = api.wrap(71)
      const other = api.wrap(81)
      const root = api.goo_alloc(n * 4)
      const words = () => new Uint32Array(api.memory.buffer, root, n)
      words().fill(item)
      words()[0] = root
      words()[n - 1] = other
      api.goo_release(item)
      api.goo_release(other)
      const before = api.memory.buffer.byteLength
      api.goo_collect()
      assert.equal(api.goo_live(), 5)
      assert.equal(api.value(item), 144)
      assert.equal(api.value(other), 164)
      assert.ok(api.memory.buffer.byteLength - before <= 4 * 65536)
      words().fill(0, 0, n - 1)
      api.goo_collect()
      assert.equal(api.goo_live(), 3)
      assert.equal(api.value(other), 164)
      words()[n - 1] = 0
      api.goo_collect()
      assert.equal(api.goo_live(), 1)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn large_sliced_views_search_their_owners_without_copying() {
  let bytes = binary(include_str!("fixtures/search_patterns.goo"));
  for engine in ["bun", "node"] {
    host(
      bytes.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"))
      const api = new WebAssembly.Instance(mod).exports
      const pack = (...values) => {
        const p = api.goo_alloc(4 * values.length)
        new Uint32Array(api.memory.buffer, p, values.length).set(values)
        return p
      }
      const n = (1 << 22) - 5
      const owner = api.goo_alloc(n + 5)
      new DataView(api.memory.buffer).setUint32(owner, n + 1, true)
      const data = new Uint8Array(api.memory.buffer, owner + 4, n + 1)
      data.fill(97)
      data[0] = data[8] = data[n] = 255
      const view = pack(n, owner, 1, 1)
      const pair = pack(2, owner, n - 1, 1)
      const empty = pack(0, owner, n + 1, 1)
      const targets = pack(pack(1, owner, 1, 1), pack(1, 0), view)
      const before = api.memory.buffer.byteLength
      const live = api.goo_live()
      assert.equal(api.within(view, pair, 4, 10), 6)
      assert.equal(api.within(view, pair, -3, n), n - 2)
      assert.equal(api.within(view, empty, n, n), n)
      assert.equal(api.within(view, view, 1, n), -1)
      assert.equal(api.repeat_count(view, view), 1)
      assert.equal(api.repeat_count(view, pair), 2)
      assert.equal(api.choices(view, targets), 1)
      assert.equal(api.another(view, view), 1)
      api.goo_collect()
      assert.equal(api.goo_live(), live)
      assert.ok(api.memory.buffer.byteLength - before <= 4 * 65536)
      const outside = pack(n, owner, 2, 1)
      assert.throws(() => api.within(outside, pair, 0, 1), WebAssembly.RuntimeError)
      "#,
    );
  }
}

#[test]
fn character_tests_cover_all_scalars_and_octets_without_copying_whole_buffers() {
  let module = binary(include_str!("fixtures/character_tests.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const crypto = require("node:crypto")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const input = api.goo_alloc(8)
      const view = api.goo_alloc(16)
      const memory = () => Buffer.from(api.memory.buffer)
      let buf = memory()
      buf.fill(255, input + 4, input + 8)
      buf.writeUInt32LE(0, input)
      assert.equal(api.text_flags(input), 129)
      // Each byte encodes the eight native CPython 3.14 tests. Leave
      // surrogate slots at zero. Unused bytes after each scalar are dirty.
      const flags = Buffer.alloc(0x110000)
      for (let cp = 0; cp < flags.length; cp++) {
        if (cp >= 0xd800 && cp <= 0xdfff) continue
        if (buf.buffer !== api.memory.buffer) buf = memory()
        const n = buf.write(String.fromCodePoint(cp), input + 4, 4, "utf8")
        buf.writeUInt32LE(n, input)
        flags[cp] = api.text_flags(input)
      }
      const digest = crypto.createHash("sha256").update(flags).digest("hex")
      assert.equal(digest, "9e3d8851208e2033d455d4081c30e82011482056d783098498b62e20b90ec138")
      buf = memory()
      const pack = (...words) => words.forEach((v, i) => buf.writeUInt32LE(v, view + 4*i))
      pack(1, input, 1, 1)
      for (let b = 0; b < 256; b++) {
        const digit = b >= 48 && b <= 57
        const alpha = (b >= 65 && b <= 90) || (b >= 97 && b <= 122)
        const space = (b >= 9 && b <= 13) || b === 32
        const expected = Number(b < 128) + 2*space + 4*alpha + 8*(digit || alpha) + 32*digit
        buf.writeUInt32LE(1, input)
        buf[input + 4] = b
        assert.equal(api.bytes_flags(input), expected)
        assert.equal(api.array_flags(input), expected)
        buf.writeUInt32LE(3, input)
        buf[input + 4] = buf[input + 6] = 255
        buf[input + 5] = b
        assert.equal(api.view_flags(view), expected)
      }
      const n = 8 * 1024 * 1024
      const owner = api.goo_alloc(n + 8)
      buf = memory()
      const before = buf.byteLength
      buf.writeUInt32LE(n, owner)
      buf.fill(65, owner + 4, owner + 4 + n)
      assert.equal(api.letter(owner), 1)
      assert.equal(api.printable(owner), 1)
      buf.fill(49, owner + 5, owner + 3 + n)
      pack(n - 2, owner, 1, 0)
      assert.equal(api.digits(view), 1)
      buf[owner + 2 + n] = 0xff
      assert.equal(api.digits(view), 0)
      assert.equal(api.memory.buffer.byteLength, before)
      pack(n, owner, 1, 0)
      assert.throws(() => api.digits(view), WebAssembly.RuntimeError)
      "#,
    );
  }
}

#[test]
fn case_methods_match_the_unicode_16_reference_and_preserve_view_bounds() {
  let module = binary(include_str!("fixtures/case_methods.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const crypto = require("node:crypto")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const digest = buf => crypto.createHash("sha256").update(buf).digest("hex")
      const input = api.goo_alloc(6 * 1024 * 1024 + 4)
      let buf = memory()
      const flags = Buffer.alloc(0x110000 - 0x800)
      // Write every scalar separated by NUL for independent mappings.
      // A second slot holds one scalar at a time for the three tests.
      const scratch = api.goo_alloc(8)
      let n = 0, offset = input + 4
      for (let cp = 0; cp <= 0x10ffff; cp++) {
        if (cp >= 0xd800 && cp <= 0xdfff) continue
        if (buf.buffer !== api.memory.buffer) buf = memory()
        const text = String.fromCodePoint(cp)
        const len = buf.write(text, scratch + 4, 4, "utf8")
        buf.writeUInt32LE(len, scratch)
        offset += buf.write(text, offset, 4, "utf8")
        buf[offset++] = 0
        flags[n++] = api.text_case(scratch)
      }
      assert.equal(digest(flags), "8c6bca8d5be64c23a8fda8ae6d8db578823b6637ee284d46d6156c39833746b2")
      memory().writeUInt32LE(offset - input - 5, input)
      for (const [fn, expected] of [
        [api.text_title, "0c66bf04824e3944f1e3b020fddad74290483d8167591f964efc7cad221a0969"],
        [api.text_capitalize, "f6c773b85c818214521d7a901cbe38a0f94032d17be04b159e013445c9a93fe0"],
        [api.text_swapcase, "b1203497e61154f13a15c92a01bba06d86dec8546e9f3f54a021334e1c18d1f3"],
        [api.text_casefold, "292b566fa603ba5f8d671d551e47349b6d1acac56223fd7ce54c25a820c3d21b"],
      ]) {
        const result = fn(input)
        buf = memory()
        const end = result + 4 + buf.readUInt32LE(result)
        assert.equal(digest(buf.subarray(result + 4, end)), expected)
        api.goo_release(result)
        api.goo_collect()
      }
      const view = api.goo_alloc(16)
      buf = memory()
      const size = 3 * 1000000
      buf.writeUInt32LE(size + 2, input)
      buf.fill("Aa ", input + 5, input + 5 + size)
      buf[input + 4] = buf[input + 5 + size] = 97
      for (const [i, v] of [size, input, 1, 1].entries()) buf.writeUInt32LE(v, view + i*4)
      const before = buf.byteLength
      assert.equal(api.view_case(view), 4)
      assert.equal(api.memory.buffer.byteLength, before)
      buf[input + 5 + size - 2] = 65
      assert.equal(api.view_case(view), 0)
      "#,
    );
  }
}

#[test]
fn associated_functions_only_reach_the_host_through_package_exports() {
  let bytes = binary(include_str!("fixtures/associated.goo"));
  for runtime in ["bun", "node"] {
    host(
      bytes.clone(),
      runtime,
      r#"
      const assert = require('node:assert/strict')
      const data = require('node:fs').readFileSync('program.wasm')
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      assert(api.memory instanceof WebAssembly.Memory)
      const names = ['_start', 'new', 'main', 'adder', 'Offset::new', 'Offset::main', 'Offset::memory', 'Offset::adder']
      for (const name of names) {
        assert.equal(api[name], undefined)
      }
      const f = api.offset(8)
      api.goo_collect()
      assert.equal(api.apply(f, 17), 42)
      api.goo_release(f)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn hexadecimal_conversions_read_sliced_host_buffers_and_bound_the_output() {
  let module = binary(include_str!("fixtures/hex.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const max = 16 * 1024 * 1024
      const source = api.goo_alloc(2 * max + 32)
      const view = api.goo_alloc(16)
      const sep = api.goo_alloc(8)
      const pack = (ptr, ...words) => words.forEach((n, i) => memory().writeUInt32LE(n, ptr + 4*i))
      const read = ptr => memory().subarray(ptr + 4, ptr + 4 + memory().readUInt32LE(ptr))
      pack(sep, 1, 45)
      pack(source, 10)
      memory().write("!67 6F 6f?", source + 4)
      pack(view, 8, source, 1, 0)
      const a = api.parse_view(view)
      const b = api.parse_view(view)
      assert.notEqual(a, b)
      read(a)[0] = 71
      assert.equal(read(b).toString(), "goo")
      const dump = api.dump(view, sep, -3)
      assert.equal(read(dump).toString(), "363720-364620-3666")
      for (const ptr of [a, b, dump]) api.goo_release(ptr)
      api.goo_collect()
      const n = 2 * max + 6
      pack(source, n + 2)
      memory().fill("af", source + 5, source + 5 + 2*max)
      memory().write("\t\n\v\f\r ", source + 5 + 2*max)
      pack(view, n, source, 1, 1)
      const result = api.parse_view(view)
      assert.equal(read(result).length, max)
      assert.equal(read(result)[max - 1], 175)
      api.goo_release(result)
      api.goo_collect()
      memory().write("01", source + 5 + 2*max)
      assert.throws(() => api.parse_view(view), WebAssembly.RuntimeError)
      pack(view, n, source, 3, 1)
      assert.throws(() => api.parse_view(view), WebAssembly.RuntimeError)
      pack(view, 5592406, source, 1, 1)
      assert.throws(() => api.dump(view, sep, 1), WebAssembly.RuntimeError)
      "#,
    );
  }
}

#[test]
fn integer_bytes_keep_signed_host_integers_separate_from_packet_order() {
  let module = binary(include_str!("fixtures/integer_bytes.goo"));
  for runtime in ["bun", "node"] {
    host(
      module.clone(),
      runtime,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const put = (p, ...ns) => ns.forEach((n, i) => memory().writeUInt32LE(n, p + i*4))
      const read = p => memory().subarray(p + 4, p + 4 + memory().readUInt32LE(p))
      const text = s => {
        const p = api.goo_alloc(4 + s.length)
        put(p, s.length)
        read(p).write(s)
        return p
      }
      const big = text("big")
      const little = text("little")
      const max = 16 * 1024 * 1024
      const source = api.goo_alloc(max + 16)
      const view = api.goo_alloc(16)
      assert.equal(api.fixed_length(-2147483648), 32)
      assert.equal(api.fixed_population(-2147483648), 1)
      put(source, 4)
      read(source).set([0, 0xd4, 0xfe, 0])
      put(view, 2, source, 1, 1)
      const neg = api.unpack(view, little, 1)
      const pos = api.unpack(view, little, 0)
      assert.deepEqual([...read(neg)], [0xd4, 0xfe])
      assert.deepEqual([...read(pos)], [0xd4, 0xfe, 0])
      assert.equal(api.length(neg), 9)
      assert.equal(api.population(neg), 4)
      const packet = api.pack(neg, 4, big, 1)
      const raw = api.pack(pos, 2, big, 0)
      assert.deepEqual([...read(packet)], [255, 255, 0xfe, 0xd4])
      assert.deepEqual([...read(raw)], [0xfe, 0xd4])
      for (const p of [neg, pos, packet, raw]) api.goo_release(p)
      api.goo_collect()

      // Host inputs can have arbitrarily many redundant sign bytes.
      put(source, max + 6)
      put(view, max + 4, source, 1, 1)
      read(source).fill(255)
      const minus_one = api.unpack(view, big, 1)
      assert.deepEqual([...read(minus_one)], [255])
      read(source).fill(0)
      read(source)[1] = 1
      const one = api.unpack(view, little, 0)
      assert.deepEqual([...read(one)], [1])
      assert.throws(() => api.pack(minus_one, 0, big, 1), WebAssembly.RuntimeError)
      assert.throws(() => api.pack(one, max + 1, big, 0), WebAssembly.RuntimeError)
      assert.throws(() => api.unpack(view, big, 0), WebAssembly.RuntimeError)
      read(source).fill(255)
      read(source)[max + 4] = 0
      assert.throws(() => api.unpack(view, little, 1), WebAssembly.RuntimeError)
      put(view, max + 1, source, 1, 1)
      read(source).fill(0)
      read(source)[1] = 1
      assert.throws(() => api.unpack(view, big, 0), WebAssembly.RuntimeError)
      put(view, max + 6, source, 1, 1)
      assert.throws(() => api.unpack(view, big, 1), WebAssembly.RuntimeError)
      "#,
    );
  }
}

#[test]
fn numeric_ratios_preserve_finite_bits_and_keep_the_pair_reachable() {
  let module = binary(include_str!("fixtures/ratios.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const bits = Buffer.alloc(8)
      const read = (buf, p) => {
        const width = buf.readUInt32LE(p)
        let value = buf[p + 3 + width] & 128 ? -1n : 0n
        for (let i = width - 1; i >= 0; i--) {
          value = (value << 8n) + BigInt(buf[p + 4 + i])
        }
        return value
      }
      const pair = p => {
        const buf = Buffer.from(api.memory.buffer)
        return [read(buf, buf.readUInt32LE(p)), read(buf, buf.readUInt32LE(p + 4))]
      }
      const high = 1n << 52n
      const saved = []
      for (let e = 0; e < 2047; e++) {
        for (const f of [0n, 1n, high / 2n - 1n, high / 2n, high - 1n]) {
          let mantissa = e ? high + f : f
          let power = Math.max(1, e) - 1075
          // Divide out powers of two without converting through decimal.
          if (!mantissa) power = 0
          while (power < 0 && !(mantissa & 1n)) {
            mantissa >>= 1n
            power++
          }
          const num = mantissa << BigInt(Math.max(0, power))
          const den = 1n << BigInt(Math.max(0, -power))
          bits.writeBigUInt64LE(BigInt(e) * high + f)
          for (const sign of [1, -1]) {
            const x = sign * bits.readDoubleLE()
            assert.equal(api.whole(x), Number(Number.isInteger(x)))
            const p = api.ratio(x)
            if (e % 113 === 0) saved.push([p, BigInt(sign)*num, den])
            assert.deepEqual(pair(p), [BigInt(sign)*num, den])
            assert.equal(api.check_pair(p), x || 0)
            if (e % 113 !== 0) api.goo_release(p)
          }
        }
      }
      api.goo_collect()
      for (const [p, n, d] of saved) {
        assert.deepEqual(pair(p), [n, d])
        api.goo_release(p)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const value of [Infinity, -Infinity, NaN]) {
        assert.equal(api.whole(value), 0)
        assert.throws(() => api.ratio(value), WebAssembly.RuntimeError)
      }
      "#,
    );
  }
}

#[test]
fn hexadecimal_floats_read_long_inputs_in_place_and_preserve_every_exponent() {
  let module = binary(include_str!("fixtures/hex_floats.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const bits = Buffer.alloc(8)
      const high = 1n << 52n
      for (let e = 0; e < 2047; e++) {
        for (const f of [0n, 1n, high / 2n - 1n, high / 2n, high - 1n]) {
          bits.writeBigUInt64LE(BigInt(e) * high + f)
          for (const sign of [1, -1]) {
            const x = sign * bits.readDoubleLE()
            const p = api.show(x)
            const buf = Buffer.from(api.memory.buffer)
            const text = buf.toString("utf8", p + 4, p + 4 + buf.readUInt32LE(p))
            const exp = Math.max(e, 1) - 1023
            const power = (exp < 0 ? "" : "+") + exp
            const fraction = f.toString(16).padStart(13, "0")
            const number = x ? Number(e !== 0) + "." + fraction + "p" + power : "0.0p+0"
            assert.equal(text, (sign < 0 ? "-" : "") + "0x" + number)
            assert.equal(api.read(p), x)
            api.goo_release(p)
          }
        }
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const n = 16 * 1024 * 1024 + 1
      const p = api.goo_alloc(n + 32)
      const buf = Buffer.from(api.memory.buffer)
      buf.write("-0x1", p + 4)
      buf.fill(48, p + 8, p + 8 + n)
      const suffix = buf.write("p-" + (4 * n), p + 8 + n)
      buf.writeUInt32LE(4 + n + suffix, p)
      assert.equal(api.read(p), -1)
      assert.equal(api.memory.buffer.byteLength, buf.length)
      "#,
    );
  }
}

#[test]
fn integer_bases_round_trip_signed_values_and_skip_long_zero_padding() {
  let module = binary(include_str!("fixtures/integer_bases.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const input = api.goo_alloc(1024)
      const text = p => {
        const buf = Buffer.from(api.memory.buffer)
        const result = buf.toString("utf8", p + 4, p + 4 + buf.readUInt32LE(p))
        api.goo_release(p)
        return result
      }
      for (let b = 2; b <= 36; b++) {
        for (const n of [0n, -2147483648n, 2147483647n, 1n << 511n, -(1n << 512n) + 1n]) {
          const raw = n.toString(b).toUpperCase()
          const buf = Buffer.from(api.memory.buffer)
          buf.writeUInt32LE(buf.write(raw, input + 4), input)
          const value = api.parse(input, b)
          const abs = n < 0n ? -n : n
          const sign = n < 0n ? "-" : ""
          assert.equal(text(api.binary(value)), sign + "0b" + abs.toString(2))
          assert.equal(text(api.octal(value)), sign + "0o" + abs.toString(8))
          assert.equal(text(api.hexadecimal(value)), sign + "0x" + abs.toString(16))
          api.goo_release(value)
          if (abs <= 2147483648n) assert.equal(api.narrow(input, b), Number(n))
        }
      }
      api.goo_collect()
      const size = 16 * 1024 * 1024 + 17
      const p = api.goo_alloc(size + 4)
      const buf = Buffer.from(api.memory.buffer)
      buf.writeUInt32LE(size, p)
      buf.fill(48, p + 4, p + 4 + size)
      buf.write("fe", p + 2 + size)
      assert.equal(api.narrow(p, 16), 254)
      assert.equal(text(api.normalize(p, 16)), "0xfe")
      assert.equal(api.memory.buffer.byteLength, buf.length)
      buf.writeUInt32LE(8, input)
      buf.write("80000000", input + 4)
      assert.throws(() => api.narrow(input, 16), WebAssembly.RuntimeError)
      "#,
    );
  }
}

#[test]
fn loop_results_survive_collection_with_captured_iteration_data() {
  let module = binary(include_str!("fixtures/loop_expressions.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      assert.equal(typeof api.spin, "function")
      const cases = [0, 7, 8, 100000, 59000].flatMap(n =>
        [api.snapshot, api.nested_snapshot].map(fn => [n, fn(n)])
      )
      api.goo_collect()
      for (const [n, p] of cases) {
        const label = "row " + n + " · 梅"
        const buf = Buffer.from(api.memory.buffer)
        for (const offset of [0, 4]) {
          const value = buf.readUInt32LE(p + offset)
          const end = value + 4 + buf.readUInt32LE(value)
          assert.deepEqual(buf.subarray(value + 4, end), Buffer.from(label))
        }
        assert.equal(api.evaluate(p), n + label.length)
        api.goo_release(p)
        api.goo_collect()
      }
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn divmod_pairs_keep_children_alive_without_tracing_binary64_bits() {
  let module = binary(include_str!("fixtures/divmod.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const read = (p, real) => {
        const mem = Buffer.from(api.memory.buffer)
        return [p, p + 4].map(slot => {
          const field = mem.readUInt32LE(slot)
          if (real) return mem.readDoubleLE(field)
          return mem.readIntLE(field + 4, mem.readUInt32LE(field))
        })
      }
      const saved = []
      for (let x = -2048; x <= 2048; x++) {
        for (const y of [-31, 13]) {
          const a = x * 1048575
          const q = Math.floor(a / y)
          const expected = [q || 0, a - q * y]
          const p = api.fixed(a, y)
          assert.deepEqual(read(p, false), expected)
          if (x % 257 === 0) saved.push([p, expected])
          else api.goo_release(p)
        }
      }
      const near = api.reals(1, 0.1)
      const zeros = api.reals(0, -2)
      api.goo_collect()
      for (const [p, expected] of saved) {
        assert.deepEqual(read(p, false), expected)
        api.goo_release(p)
      }
      assert.deepEqual(read(near, true), [9, 0.09999999999999995])
      assert.deepEqual(read(zeros, true), [-0, -0])
      api.goo_release(near)
      api.goo_release(zeros)
      const wide = api.fixed(-2147483648, -1)
      assert.deepEqual(read(wide, false), [2147483648, 0])
      // The remainder contains a valid pointer in its low word.
      const tiny = wide * Number.MIN_VALUE
      const subnormal = api.reals(tiny, 1)
      api.goo_release(wide)
      api.goo_collect()
      assert.equal(api.goo_live(), 3)
      assert.deepEqual(read(subnormal, true), [0, tiny])
      api.goo_release(subnormal)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      assert.throws(() => api.fixed(1, 0), WebAssembly.RuntimeError)
      assert.throws(() => api.reals(1, -0), WebAssembly.RuntimeError)
      "#,
    );
  }
}

#[test]
fn modular_powers_preserve_integer_layout_for_every_input_kind() {
  let module = binary(include_str!("fixtures/modular_powers.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const small = p => memory().readIntLE(p + 4, memory().readUInt32LE(p))
      const slots = [api.goo_alloc(8), api.goo_alloc(8), api.goo_alloc(8)]
      const saved = []
      for (let kind = 0; kind < 8; kind++) {
        const pow = api["power_" + kind.toString(2).padStart(3, "0")]
        for (let a = -9; a <= 9; a++) {
          for (let m = -11; m <= 11; m++) {
            if (!m) continue
            const reduce = x => (x % m + m) % m || 0
            for (const e of [-5, -1, 0, 1, 4, 13]) {
              let base = a
              if (e < 0) {
                // Find the inverse by inspecting a single period.
                base = 0
                while (base < Math.abs(m) && reduce(a * base) !== reduce(1)) base++
                if (base === Math.abs(m)) continue
              }
              let expected = reduce(1)
              for (let i = 0; i < Math.abs(e); i++) expected = reduce(expected * base)
              const args = [a, e, m].map((x, i) => {
                if (!(kind & (4 >> i))) return x
                memory().writeUInt32LE(4, slots[i])
                memory().writeInt32LE(x, slots[i] + 4)
                return slots[i]
              })
              const p = pow(...args)
              assert.equal(small(p), expected)
              if (a === 3 && e === -1 && m === 11) saved.push(p)
              else api.goo_release(p)
            }
          }
        }
      }
      const width = 2048
      const m = api.goo_alloc(width + 8)
      memory().writeUInt32LE(width + 1, m)
      memory().fill(255, m + 4, m + 4 + width)
      memory()[m + 4 + width] = 0
      const inverse = api.power_001(2, -1, m)
      const cube = api.power_001(2, 3, m)
      api.goo_collect()
      assert.equal(small(cube), 8)
      assert.equal(memory().readUInt32LE(inverse), width + 1)
      assert.equal(memory()[inverse + 3 + width], 128)
      assert.equal(memory()[inverse + 4 + width], 0)
      assert.equal(memory().subarray(inverse + 4, inverse + 3 + width).every(x => x === 0), true)
      assert.equal(saved.length, 8)
      for (const p of saved) {
        assert.equal(small(p), 4)
        api.goo_release(p)
      }
      api.goo_release(inverse)
      api.goo_release(cube)
      api.goo_collect()
      assert.throws(() => api.power_000(2, -1, 6), WebAssembly.RuntimeError)
      assert.throws(() => api.power_000(1, 1, 0), WebAssembly.RuntimeError)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn padding_uses_visible_view_bytes_and_keeps_saved_outputs_alive() {
  let module = binary(include_str!("fixtures/padding.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const input = raw => {
        const bytes = Buffer.from(raw)
        const p = api.goo_alloc(4 + bytes.length)
        memory().writeUInt32LE(bytes.length, p)
        bytes.copy(memory(), p + 4)
        return p
      }
      const read = p => memory().subarray(p + 4, p + 4 + memory().readUInt32LE(p))
      const view = (owner, offset, count) => {
        const p = api.goo_alloc(16)
        const fields = [count, owner, offset, 1]
        fields.forEach((word,i) => memory().writeUInt32LE(word, p + i * 4))
        return p
      }
      const raw = input("X-9Y")
      const octet = input([255])
      const source = view(raw, 1, 2)
      const fill = view(raw, 3, 1)
      const centered = api.view_center(source, 5, fill)
      const signed = api.view_zfill(source, 5)
      const copy = api.array_ljust(raw, 2, octet)
      const padded = api.array_rjust(raw, 7, octet)
      read(raw).fill(42)
      read(octet).fill(0)
      const text = input("茶")
      const leaf = input("🌿")
      for (let n = 0; n < 2048; n++) {
        const p = api.text_center(text, n, leaf)
        const extra = Math.max(n - 1, 0)
        const left = Math.floor(extra / 2)
        assert.equal(read(p).toString(), "🌿".repeat(left) + "茶" + "🌿".repeat(extra - left))
        api.goo_release(p)
      }
      api.goo_collect()
      assert.equal(read(centered).toString(), "YY-9Y")
      assert.equal(read(signed).toString(), "-0009")
      assert.equal(read(copy).toString(), "X-9Y")
      assert.deepEqual([...read(padded)], [255, 255, 255, 88, 45, 57, 89])
      for (const p of [centered, signed, copy, padded]) api.goo_release(p)
      const bad = input("")
      assert.throws(() => api.text_rjust(text, 0, bad), WebAssembly.RuntimeError)
      assert.throws(() => api.raw_center(raw, 0, raw), WebAssembly.RuntimeError)
      assert.throws(() => api.text_ljust(text, 2147483647, leaf), WebAssembly.RuntimeError)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn expandtabs_handles_slices_and_long_host_inputs_across_collections() {
  let module = binary(include_str!("fixtures/expandtabs.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const input = raw => {
        const bytes = Buffer.from(raw)
        const p = api.goo_alloc(4 + bytes.length)
        memory().writeUInt32LE(bytes.length, p)
        bytes.copy(memory(), p + 4)
        return p
      }
      const read = p => memory().subarray(p + 4, p + 4 + memory().readUInt32LE(p))
      const view = (owner, offset, count) => {
        const p = api.goo_alloc(16)
        const fields = [count, owner, offset, 1]
        fields.forEach((word,i) => memory().writeUInt32LE(word, p + i * 4))
        return p
      }
      const expand = (s, size = 8) => {
        let column = 0
        let out = ""
        for (const c of s) {
          if (c === "\t") {
            if (size > 0) {
              const spaces = size - column % size
              column += spaces
              out += " ".repeat(spaces)
            }
          } else {
            out += c
            column = (c === "\r" || c === "\n") ? 0 : column + 1
          }
        }
        return out
      }
      const sample = "\t\t茶\t🦀\té\r\n1\t\u0301\u2028\t"
      const text = input(sample)
      const all = Buffer.from(Array.from({length: 256}, (_,i) => i))
      const raw = input(all)
      const source = view(raw, 5, 246)
      const visible = all.subarray(5, 251).toString("latin1")
      const saved = api.view_default(source)
      const copy = api.array(raw, 1)
      for (let n = -3; n < 1024; n++) {
        for (const [p, expected, encoding] of [
          [api.text(text, n), expand(sample, n), "utf8"],
          [api.array(raw, n), expand(all.toString("latin1"), n), "latin1"],
          [api.view(source, n), expand(visible, n), "latin1"],
        ]) {
          assert.equal(read(p).toString(encoding), expected)
          api.goo_release(p)
        }
      }
      read(raw).fill(42)
      api.goo_collect()
      assert.equal(read(saved).toString("latin1"), expand(visible))
      assert.equal(read(copy).toString("latin1"), expand(all.toString("latin1"), 1))
      api.goo_release(saved)
      api.goo_release(copy)
      const limit = 16 * 1024 * 1024
      const long = input("\t".repeat(8191) + "🦀" + "\t".repeat(limit))
      const result = api.text(long, 0)
      assert.equal(read(result).toString(), "🦀")
      api.goo_release(result)
      const tail = view(long, 3, read(long).length - 4)
      const short = api.view(tail, -2147483648)
      assert.equal(read(short).toString(), "🦀")
      api.goo_release(short)
      read(long).fill(10)
      assert.throws(() => api.raw(long, 0), WebAssembly.RuntimeError)
      assert.throws(() => api.text(text, 2147483647), WebAssembly.RuntimeError)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn condition_chains_short_circuit_and_preserve_escaping_captures() {
  let module = binary(include_str!("fixtures/condition_chains.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      function oracle(x, y, z) {
        const first = x >= -4
        const second = first && x % 3 !== 0
        const third = second && x <= 10
        const fourth = third && (x + y) % 3 !== 0
        const success = fourth && x + y >= z
        const fallback = !success && z % 3 !== 0
        const bits = first + 2 * second + 4 * third + 8 * fourth + 16 * !success + 32 * fallback
        const value = success ? x + y : fallback && z > 0 ? -z : 0
        return bits * 256 + value + 128
      }
      for (let x = -6; x <= 12; x++) {
        for (let y = -9; y <= 9; y++) {
          for (let z = -7; z <= 9; z++) {
            assert.equal(api.trace(x, y, z), oracle(x, y, z))
          }
        }
      }
      const saved = []
      for (let n = -10; n < 1024; n++) saved.push([n, api.keep(n)])
      api.goo_collect()
      for (const [n, f] of saved) {
        const expected = n < 0 || n % 3 === 2 ? n : 3 * n + n % 3 + 1
        assert.equal(api.read(f), expected)
        api.goo_release(f)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn match_guards_visit_the_first_alternative_once_and_keep_captures_alive() {
  let module = binary(include_str!("fixtures/match_guards.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      function oracle(x, y, z) {
        const first = y === 1 || x === 2
        const n = y === 1 ? x : y
        const passes = first && n % 3 !== 0
        const accepted = passes && n > z
        const next = !accepted && x > y
        const second = next && (x + y) % 3 !== 0
        const last = !accepted && !second
        const bits = 1 + 2 * first + 4 * passes + 8 * !accepted + 16 * next + 32 * second + 64 * last
        const value = accepted ? n : second ? x + y + z : z % 3 ? x - z : 0
        return bits * 256 + value + 128
      }
      for (let x = -6; x <= 12; x++) {
        for (let y = -9; y <= 9; y++) {
          for (let z = -7; z <= 9; z++) {
            assert.equal(api.trace(x, y, z), oracle(x, y, z))
          }
        }
      }
      const saved = []
      for (let n = -10; n < 1024; n++) saved.push([n, api.keep(n)])
      api.goo_collect()
      for (const [n, f] of saved) {
        const expected = n < 0 || n % 3 === 2 ? n : 3 * n + n % 3 + 1
        assert.equal(api.read(f), expected)
        api.goo_release(f)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn whole_patterns_keep_the_chosen_projection_and_release_all_roots() {
  let module = binary(include_str!("fixtures/at_bindings.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      function oracle(x, y, z) {
        const matched = y === 1 || z === 2
        const n = y === 1 ? x : z
        let value = x < z ? 3 * x + 5 * z - y : y
        if (matched && n > 0) {
          const [a, b] = y === 1 ? [x, y] : [y, z]
          value = 7 * x + 5 * a + 3 * b + n
        }
        return (matched ? 3 : 1) * 1024 + value
      }
      for (let x = -6; x <= 12; x++) {
        for (let y = -9; y <= 9; y++) {
          for (let z = -7; z <= 9; z++) {
            assert.equal(api.trace(x, y, z), oracle(x, y, z))
          }
        }
      }
      const saved = []
      for (let n = -10; n < 1024; n++) saved.push([n, api.keep(n)])
      api.goo_collect()
      for (const [n, f] of saved) {
        const expected = 2 * n + (n < 0 ? 1 : 3)
        assert.equal(api.read(f), expected)
        api.goo_release(f)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn range_patterns_agree_with_comparisons_and_retain_large_integers() {
  let module = binary(include_str!("fixtures/range_patterns.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      function region(x, y) {
        let seen = 1
        const left = -8 <= x && x <= 8
        if (left || (-4 <= y && y < 4)) {
          seen += 2
          if ((left ? x : y) < 0) {
            seen += 4
            if (y >= 0) return 10 * seen + 1
          }
        }
        const extreme = x === -2147483648 || x === 2147483647
        const outer = x < -128 && y < 0 || x >= 128 && y >= 0
        const middle = x >= -128 && x < 128 && y >= 0 && y <= 255
        return 10 * seen + (extreme ? 2 : outer ? 3 : middle ? 4 : y < 0 ? 5 : 6)
      }
      const values = [-2147483648, -2147483647, 2147483646, 2147483647, -129, -128, 127, 128, 255, 256]
      for (let i = -16; i <= 16; i++) values.push(i)
      for (const x of values) {
        for (const y of values) assert.equal(api.region(x, y), region(x, y))
      }
      const unit = 1n << 128n
      const saved = []
      for (let k = -4; k <= 4; k++) {
        for (let b = -64; b <= 64; b++) {
          const x = BigInt(k) * unit + BigInt(b)
          const expected = x < -2n * unit ? 1 : x < 0n ? 2 : x === 0n ? 3 : x < unit ? 4 : 5
          saved.push([api.save(k, b), expected])
        }
      }
      api.goo_collect()
      for (const [f, expected] of saved) {
        assert.equal(api.read(f), expected)
        api.goo_release(f)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn rounded_floats_and_large_integers_agree_at_decimal_boundaries() {
  let module = binary(include_str!("fixtures/round.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const read = p => {
        const buf = Buffer.from(api.memory.buffer)
        const width = buf.readUInt32LE(p)
        const hex = Buffer.from(buf.subarray(p + 4, p + 4 + width)).reverse().toString("hex")
        return BigInt.asIntN(width * 8, BigInt("0x" + hex))
      }
      function check(p, expected) {
        assert.equal(read(p), expected)
        api.goo_release(p)
      }
      for (const [x, n, y] of [
        [1.125, 2, 1.12], [1.375, 2, 1.38], [2.675, 2, 2.67],
        [-0.5, 0, -0], [-0.05, 0, -0], [-0, 8, -0], [5e-324, 323, 0],
        [5e-324, 324, 5e-324], [-Number.MAX_VALUE, -309, -0],
        [Infinity, -1, Infinity], [-Infinity, 3, -Infinity], [NaN, 2, NaN],
      ]) assert.equal(api.places(x, n), y)
      for (const x of [Number.MIN_VALUE, -0, 2.675, -3.5, Number.MAX_VALUE]) {
        assert.equal(api.huge(x, 1), x)
        assert.equal(api.huge(x, 0), x < 0 || Object.is(x, -0) ? -0 : 0)
      }
      for (const [x, y] of [[2147483647, 2147483650n], [-2147483648, -2147483650n]]) {
        check(api.tens(x), y)
      }
      const saved = []
      for (let i = -1024; i <= 1024; i++) {
        const expected = BigInt(i % 2 ? i + 1 : i)
        check(api.whole(i + 0.5), expected)
        const p = api.nearest(i + 0.5)
        if (i % 16 === 0) saved.push([p, expected])
        else check(p, expected)
      }
      check(api.whole(Number.MAX_VALUE), ((1n << 53n) - 1n) << 971n)
      api.goo_collect()
      for (const [p, n] of saved) check(p, n)
      const input = api.goo_alloc(1024)
      function put(n) {
        const width = Math.ceil(((n < 0n ? -n : n).toString(2).length + 1) / 8)
        const buf = Buffer.from(api.memory.buffer)
        const bits = BigInt.asUintN(width * 8, n).toString(16).padStart(2 * width, "0")
        buf.writeUInt32LE(width, input)
        Buffer.from(bits, "hex").reverse().copy(buf, input + 4)
      }
      for (let k = 1; k <= 300; k++) {
        const unit = 10n ** BigInt(k)
        const base = BigInt(k * k + 3)
        for (const d of [-1n, 0n, 1n]) {
          const x = base * unit + unit / 2n + d
          const expected = (base + BigInt(d > 0n || d === 0n && base % 2n === 1n)) * unit
          for (const sign of [-1n, 1n]) {
            put(sign * x)
            check(api.coarse(input, -k), sign * expected)
            check(api.distant(input), 0n)
          }
        }
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const x of [Infinity, -Infinity, NaN]) {
        assert.throws(() => api.whole(x), WebAssembly.RuntimeError)
        assert.throws(() => api.nearest(x), WebAssembly.RuntimeError)
      }
      assert.throws(() => api.places(Number.MAX_VALUE, -308), WebAssembly.RuntimeError)
      api.goo_reset()
      const maximum = 16 * 1024 * 1024
      const p = api.goo_alloc(maximum + 5)
      const bytes = Buffer.from(api.memory.buffer)
      bytes.writeUInt32LE(maximum + 1, p)
      bytes.fill(255, p + 4, p + 4 + maximum)
      bytes[p + 4 + maximum] = 0
      assert.throws(() => api.coarse(p, -1), WebAssembly.RuntimeError)
      "#,
    );
  }
}

#[test]
fn identifier_spelling_matches_both_unicode_positions_and_saved_calls() {
  let module = binary(include_str!("fixtures/identifiers.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const { createHash } = require("node:crypto")
      const input = api.goo_alloc(3000004)
      const host_roots = api.goo_live()
      const valid = s => {
        const buf = Buffer.from(api.memory.buffer)
        const size = buf.write(s, input + 4, 3000000, "utf8")
        buf.writeUInt32LE(size, input)
        return api.valid(input)
      }
      for (const [text, expected] of [
        ["", 0], ["_", 1], ["def", 1], ["a_2", 1], ["2nd", 0], ["a\n      ", 0],
        ["e\u0301", 1], ["\u0301e", 0], ["\u1c899", 1], ["𠀀2", 1], ["a\u0000", 0],
      ]) assert.equal(valid(text), expected)
      for (const n of [8189, 8190, 8191, 8192, 8193, 16384, 2000000]) {
        const prefix = "x".repeat(n)
        assert.equal(valid(prefix + "\u0301𠀀2"), 1)
        assert.equal(valid(prefix + "𠀀" + "2".repeat(8192) + "-"), 0)
      }
      // CPython 3.14's first and subsequent character bits, with surrogate holes.
      const flags = Buffer.alloc(0x110000)
      for (let cp = 0; cp < flags.length; cp++) {
        if (cp < 0xd800 || cp > 0xdfff) flags[cp] = api.positions(cp)
      }
      assert.equal(createHash("sha256").update(flags).digest("hex"),
        "969d3787c4678e3508f74fbe8c5872fe5416d4be2c96f0927e9957c2e19d5172")
      const saved = []
      for (let i = -12; i < 1024; i++) saved.push([i, api.saved(i)])
      api.goo_collect()
      for (const [i, f] of saved) {
        assert.equal(api.read(f), Number(i >= 0))
        api.goo_release(f)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), host_roots)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn sampled_ranges_and_unicode_cursors_keep_only_retained_items() {
  let module = binary(include_str!("fixtures/sampling.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const wasm = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(wasm)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const list = p => Array.from({length: word(p)}, (_, i) => word(p + 4 + 4*i))
      const start = api.memory.buffer.byteLength
      const n = 2147483647
      const r = api.progression(0, n, 1)
      const result = api.stats(r, 2, 0, n, 1)
      api.goo_release(r)
      api.goo_collect()
      assert.equal(word(result), 1073741824)
      for (const i of [1, 2, 3, 4]) {
        const p = word(result + 4*i)
        assert.equal(word(p), 0)
        assert.equal(word(p + 4), i % 2 ? 0 : n - 1)
      }
      const exact = 1073741824n * 1073741823n + 7n
      assert.equal(word(result + 20), Number(BigInt.asIntN(32, exact)))
      const total = word(result + 24)
      assert.equal(word(total), 8)
      assert.equal(new DataView(api.memory.buffer).getBigInt64(total + 4, true), exact)
      assert.equal(word(result + 28), 1)
      assert.equal(word(result + 32), 0)
      assert(api.memory.buffer.byteLength - start < 1024 * 1024)
      api.goo_release(result)
      assert.equal(api.count(120000, 4), 120000)
      assert.equal(api.count(120000, n), 1)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const s = "Aé海🌙e\u0301".repeat(1024)
      const utf8 = Buffer.from(s)
      const input = api.goo_alloc(4 + utf8.length)
      const base = api.goo_live()
      const buf = Buffer.from(api.memory.buffer)
      buf.writeInt32LE(utf8.length, input)
      utf8.copy(buf, input + 4)
      const held = api.saved(input, 3)
      api.goo_collect()
      const chars = [...s].reverse().filter((_, i) => i % 3 === 0)
      const saved = list(held)
      assert.equal(saved.length, chars.length)
      for (const [i, fn] of saved.entries()) {
        const item = api.read(fn)
        assert.equal(text(item), chars[i])
        api.goo_release(item)
      }
      api.goo_release(held)
      api.goo_collect()
      assert.equal(api.goo_live(), base)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn formatted_fields_keep_unicode_width_captures_and_checked_output_limits() {
  check_formatted_fields(include_str!("fixtures/field_formats.goo"));
}

#[test]
fn format_calls_keep_unicode_width_captures_and_checked_output_limits() {
  check_formatted_fields(include_str!("fixtures/format_calls.goo"));
}

fn check_formatted_fields(source: &str) {
  let module = binary(source);
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const string = s => {
        const data = Buffer.from(s)
        const p = api.goo_alloc(4 + data.length)
        const b = Buffer.from(api.memory.buffer)
        b.writeInt32LE(data.length, p)
        data.copy(b, p + 4)
        return p
      }
      const s = string("e\u0301月🌙!")
      const held = []
      for (let n = -64; n < 64; n++) held.push([n, api.saved(n, s)])
      api.goo_collect()
      for (const [n, f] of held) {
        const result = api.read(f)
        const hex = (n < 0 ? "-0x" : "+0x") + Math.abs(n).toString(16).padStart(7, "0")
        assert.equal(text(result), "[  " + hex + " e\u0301月🌙.....  ]")
        api.goo_release(result)
        api.goo_release(f)
      }
      const scalar = api.character(0x1f319)
      assert.equal(text(scalar), "***🌙***")
      api.goo_release(scalar)
      api.goo_reset()
      const crossing = "a".repeat(8191) + "🌙茶"
      assert.equal(text(api.block(string(crossing))), "a".repeat(8191) + "🌙")
      const large = string("🌙é海!" + "A".repeat(1 << 24))
      const start = api.memory.buffer.byteLength
      assert.equal(text(api.clipped(large)), "🌙é海")
      assert(api.memory.buffer.byteLength - start < 1024 * 1024)
      api.goo_reset()
      assert.equal(api.exact(string("")), 4194304)
      assert.equal(api.wide(string("abc")), 4194305)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const call of [
        () => api.character(-1),
        () => api.character(0xd800),
        () => api.character(0x110000),
        () => api.wide(string("")),
        () => api.grouped(1),
      ]) {
        assert.throws(call, WebAssembly.RuntimeError)
        api.goo_reset()
      }
      "#,
    );
  }
}

#[test]
fn real_fields_preserve_digits_and_bound_actual_output() {
  let module = binary(include_str!("fixtures/real_formats.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const check = (p, expected) => {
        assert.equal(text(p), expected)
        api.goo_release(p)
      }
      const held = []
      for (let i = -64; i <= 64; i++) {
        const sign = i < 0 ? "-" : "+"
        const units = Math.abs(i)
        const tenth = units % 2 === 0 ? "2" : "8"
        const x = (i < 0 ? -1 : 1) * (units + (units % 2 === 0 ? 0.25 : 0.75))
        held.push([api.saved(x), sign + units + "." + tenth])
      }
      held.push([api.saved(-0.0), "+0.0"], [api.saved(-0.001), "+0.0"])
      api.goo_collect()
      for (const [f, expected] of held) {
        check(api.read(f), expected)
        api.goo_release(f)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      check(api.compact(-0), "-0")
      check(api.compact(1.25), "1.25")
      const tiny = (5n ** 1074n).toString()
      check(api.compact(Number.MIN_VALUE), tiny[0] + "." + tiny.slice(1) + "e-324")
      assert.equal(api.precise(1), 1 << 24)
      assert.equal(api.too_many(Infinity), 3)
      assert.equal(api.scaled(Number.MAX_VALUE), 4)
      assert.equal(api.padded(1), 4194307)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const call of [
        () => api.precise(-0),
        () => api.too_many(1),
        () => api.scaled(0),
        () => api.padded(0),
        () => {
          const input = api.goo_alloc(133)
          const data = Buffer.from(api.memory.buffer)
          data.writeUInt32LE(129, input)
          data.fill(0, input + 4, input + 132)
          data[input + 132] = 1
          return api.amount(input)
        },
      ]) {
        assert.throws(call, WebAssembly.RuntimeError)
        api.goo_reset()
      }
      "#,
    );
  }
}

#[test]
fn complex_formats_bound_both_components_and_preserve_captures() {
  let module = binary(include_str!("fixtures/complex_formats.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const check = (p, expected) => {
        assert.equal(text(p), expected)
        api.goo_release(p)
      }
      const held = []
      for (let i = -64; i <= 64; i++) {
        const re = (i < 0 ? -1 : 1) * (Math.abs(i) + 0.25)
        const first = (i < 0 ? "-" : "+") + Math.abs(i) + ".2"
        const im = i % 2 ? -0.001 : -2.75
        held.push([api.saved(re, im), first + (i % 2 ? "+0.0j" : "-2.8j")])
      }
      api.goo_collect()
      for (const [f, expected] of held) {
        check(api.read(f), expected)
        api.goo_release(f)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      const pair = (re, im) => {
        const p = api.goo_alloc(16)
        const data = Buffer.from(api.memory.buffer)
        data.writeDoubleLE(re, p)
        data.writeDoubleLE(im, p + 8)
        return p
      }
      check(api.short(pair(0, -0)), "0-0j")
      check(api.short(pair(1.25, 0.5)), "1.25+0.5j")
      check(api.precise(pair(Infinity, -Infinity)), "INF-INFj")
      assert.equal(api.long(pair(1, 2)), 1 << 24)
      assert.equal(api.compact(pair(0, 2)), 1 << 24)
      assert.equal(api.wide(pair(1, 2)), 4194307)
      api.goo_reset()
      for (const call of [
        () => api.long(pair(-1, 2)),
        () => api.compact(pair(-0, 2)),
        () => api.wide(pair(0, 2)),
        () => api.precise(pair(0, 2)),
        () => api.precise(pair(Infinity, 0)),
      ]) {
        assert.throws(call, WebAssembly.RuntimeError)
        api.goo_reset()
      }
      "#,
    );
  }
}

#[test]
fn host_inputs_and_retained_snapshots_survive_indexed_updates() {
  let module = binary(include_str!("fixtures/indexed_updates.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const text = p => Buffer.from(api.memory.buffer, p + 4, word(p)).toString()
      const list = p => Array.from({length: word(p)}, (_, i) => word(p + 4 + 4*i))
      const entries = p => list(p).map(q => [word(q), word(q + 4)])
      const input = (...items) => {
        const p = api.goo_alloc(4 * items.length)
        const bytes = Buffer.from(api.memory.buffer)
        items.forEach((x, i) => bytes.writeInt32LE(x, p + 4*i))
        return p
      }
      const xs = input(2, 2147483647, 5)
      const data = input(3, 0x6f6f67)
      const map = input(2, input(2, 20), input(1, 10))
      assert.deepEqual(list(api.bump(xs, 0, 1)), [-2147483648, 5])
      assert.deepEqual(entries(api.add(map, 2, -4)), [[2, 16], [1, 10]])
      assert.deepEqual(entries(api.put(map, 3, 0)), [[2, 20], [1, 10], [3, 0]])
      assert.equal(text(api.patch(data, 0, 32)), "Goo")
      assert.deepEqual(list(xs), [2147483647, 5])
      assert.deepEqual(entries(map), [[2, 20], [1, 10]])
      assert.equal(text(data), "goo")
      api.goo_reset()
      const held = Array.from({length: 128}, (_, n) => api.saved(n))
      const before = api.memory.buffer.byteLength
      const counts = api.bins(120000)
      assert.deepEqual(list(counts), Array(64).fill(1875))
      api.goo_release(counts)
      api.goo_collect()
      assert(api.memory.buffer.byteLength - before < 8 * 1024 * 1024)
      for (const [n, f] of held.entries()) {
        const result = api.read(f)
        assert.deepEqual(list(word(result)).map(text), ["input " + n, "item " + n])
        assert.deepEqual(list(word(result + 4)).map(text), ["input " + n + "!", "done " + n])
        api.goo_release(result)
        api.goo_release(f)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const call of [
        () => api.bump(input(1, 3), -1, 1),
        () => api.bump(input(0), 0, 1),
        () => api.add(input(0), 1, 2),
        () => api.patch(input(1, 0), 0, 65535),
      ]) {
        assert.throws(call, WebAssembly.RuntimeError)
        api.goo_reset()
      }
      "#,
    );
  }
}

#[test]
fn integer_shift_and_power_assignments_match_native_arithmetic() {
  let module = binary(include_str!("fixtures/shift_assignments.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const data = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(data)).exports
      const read = p => {
        const buf = Buffer.from(api.memory.buffer)
        const width = buf.readUInt32LE(p)
        const hex = Buffer.from(buf.subarray(p + 4, p + 4 + width)).reverse().toString("hex")
        return BigInt.asIntN(width * 8, BigInt("0x" + hex))
      }
      function check(p, expected) {
        assert.equal(read(p), expected)
        api.goo_release(p)
      }
      function put(input, n) {
        const width = Math.ceil(((n < 0n ? -n : n).toString(2).length + 1) / 8)
        const buf = Buffer.from(api.memory.buffer)
        const bits = BigInt.asUintN(width * 8, n).toString(16).padStart(2 * width, "0")
        buf.writeUInt32LE(width, input)
        Buffer.from(bits, "hex").reverse().copy(buf, input + 4)
        return input
      }
      for (const x of [-2147483648, -31, -1, 0, 1, 31, 2147483647]) {
        for (const n of [-2147483648, -33, -1, 0, 1, 31, 32, 33, 2147483647]) {
          assert.equal(api.left(x, n), x << n)
          assert.equal(api.right(x, n), x >> n)
        }
      }
      const a = api.goo_alloc(32)
      const b = api.goo_alloc(32)
      const huge = 1n << 140n
      for (const x of [-huge-1n, -3n, -1n, 0n, 1n, 3n, huge+1n]) {
        put(a, x)
        for (const n of [0n, 1n, 2n, 7n, 64n, 199n]) {
          put(b, n)
          check(api.scale(a, b), x << n)
          check(api.reduce(a, b), x >> n)
          check(api.raise_to(a, b), x ** n)
        }
        check(api.reduce(a, put(b, huge)), x < 0n ? -1n : 0n)
      }
      check(api.scale(put(a, 0n), put(b, huge)), 0n)
      check(api.raise_to(put(a, -1n), put(b, huge+1n)), -1n)
      const original = [2, 0, 0, 0, 255, 10]
      new Uint8Array(api.memory.buffer, a, 6).set(original)
      const result = api.high_bits(a, 4)
      assert.deepEqual([...new Uint8Array(api.memory.buffer, result, 6)], [2, 0, 0, 0, 15, 10])
      assert.deepEqual([...new Uint8Array(api.memory.buffer, a, 6)], original)
      api.goo_release(result)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const operation of [api.scale, api.reduce, api.raise_to]) {
        const x = put(api.goo_alloc(8), 1n)
        const n = put(api.goo_alloc(8), -1n)
        assert.throws(() => operation(x, n), WebAssembly.RuntimeError)
        api.goo_reset()
      }
      "#,
    );
  }
}

#[test]
fn slice_assignment_preserves_host_buffers_and_traces_replaced_lists() {
  let module = binary(include_str!("fixtures/slice_assignment.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const wasm = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(wasm)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const word = p => memory().readInt32LE(p)
      const list = p => Array.from({length: word(p)}, (_, i) => word(p + 4 + 4 * i))
      const text = p => memory().toString("latin1", p + 4, p + 4 + word(p))
      const input = (data, width) => {
        const p = api.goo_alloc(4 + width * data.length)
        const raw = memory()
        raw.writeInt32LE(data.length, p)
        data.forEach((n, i) => {
          if (width === 1) raw.writeUInt8(n, p + 4 + i)
          else raw.writeInt32LE(n, p + 4 + 4 * i)
        })
        return p
      }
      const source = "abcdefgh"
      const values = [...Buffer.from(source)]
      const xs = input(values, 4), data = input(values, 1)
      for (let start = 0; start <= values.length; start++) {
        for (let end = start; end <= values.length; end++) {
          for (const n of [0, 1, 3, 4, 5, 8]) {
            const items = values.slice(0, n)
            const expected = [...values.slice(0, start), ...items, ...values.slice(end)]
            const a = api.edit(xs, start, end, input(items, 4))
            const b = api.patch(data, start, end, input(items, 1))
            assert.deepEqual(list(a), expected)
            assert.equal(text(b), String.fromCharCode(...expected))
            api.goo_release(a)
            api.goo_release(b)
          }
        }
      }
      const clip = api.clip(data, 1, 7)
      assert.equal(text(api.paste(data, 2, 5, clip)), "abbcdefgfgh")
      assert.deepEqual(list(api.edit(xs, 2, 5, xs)), [...Buffer.from("ababcdefghfgh")])
      assert.equal(text(data), source)
      assert.deepEqual(list(xs), values)
      api.goo_reset()
      const held = Array.from({length: 64}, (_, i) => api.saved(i))
      const before = api.memory.buffer.byteLength
      const pair = api.churn(12000)
      assert.deepEqual(list(word(pair)), Array.from({length: 8}, (_, i) => 11992 + i))
      assert.equal(text(word(pair + 4)), "ABCDEFGH")
      api.goo_release(pair)
      api.goo_collect()
      assert(api.memory.buffer.byteLength - before < 8 * 1024 * 1024)
      for (const [n, f] of held.entries()) {
        const result = api.read(f)
        assert.deepEqual(list(word(result)).map(text), ["item " + n, "old", "end"])
        assert.deepEqual(list(word(result + 4)).map(text), ["item " + n, "copy " + n, "new " + n, "end"])
        api.goo_release(result)
        api.goo_release(f)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const [lo, hi] of [[-1, 0], [1, 0], [0, 9], [9, 9], [-2147483648, 2147483647]]) {
        assert.throws(() => api.edit(input(values, 4), lo, hi, input([], 4)), WebAssembly.RuntimeError)
        api.goo_reset()
        assert.throws(() => api.patch(input(values, 1), lo, hi, input([], 1)), WebAssembly.RuntimeError)
        api.goo_reset()
      }
      "#,
    );
  }
}

#[test]
fn value_search_keeps_positions_compact_and_captures_alive() {
  let module = binary(include_str!("fixtures/value_search.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const wasm = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(wasm)).exports
      const max = 2147483647, min = -2147483648
      const values = [2, 3, 0, 2, 1, 2]
      const xs = api.goo_alloc(4 + 4 * values.length)
      const view = new DataView(api.memory.buffer)
      view.setInt32(xs, values.length, true)
      values.forEach((item, i) => view.setInt32(xs + 4 + 4 * i, item, true))
      const bounds = [min, -12, -6, -4, -1, 0, 1, 2, 3, 6, 7, 12, max]
      for (const key of [-1, 0, 1, 2, 3]) {
        for (const start of bounds) {
          for (const end of bounds) {
            const part = values.slice(start, end)
            const hits = part.filter(x => x === key).length
            assert.equal(api.occurrences(xs, key, start, end), hits)
            if (hits) {
              const lo = start < 0 ? Math.max(start + values.length, 0) : start
              assert.equal(api.required(xs, key, start, end), lo + part.indexOf(key))
            }
          }
        }
      }
      const bytes = api.memory.buffer.byteLength
      const r = api.progression(min, max - 1, 2)
      assert.equal(api.locate(r, max - 3), max - 1)
      const later = api.later(r, 2, min)
      for (const x of [-Infinity, NaN, 2.5, 2, -0, max - 3, 1e100]) {
        assert.equal(api.sampled(r, 2, x), Number(x === 0 || x === max - 3))
      }
      api.goo_release(r)
      api.goo_collect()
      assert.equal(api.memory.buffer.byteLength - bytes < 1024 * 1024, true)
      assert.equal(api.rows(200000), 1)
      api.goo_collect()
      assert.equal(api.read(later), 1073741823)
      api.goo_release(later)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      assert.throws(() => api.required(xs, 2, 1, 3), WebAssembly.RuntimeError)
      api.goo_reset()
      assert.throws(() => api.locate(api.progression(0, max, 2), -1), WebAssembly.RuntimeError)
      api.goo_reset()
      "#,
    );
  }
}

#[test]
fn translation_reads_host_tables_and_keeps_generated_replacements_alive() {
  let module = binary(include_str!("fixtures/translation.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const wasm = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(wasm)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const load = p => memory().readUInt32LE(p)
      const words = (...fields) => {
        const p = api.goo_alloc(fields.length * 4)
        fields.forEach((x, i) => memory().writeUInt32LE(x >>> 0, p + 4 * i))
        return p
      }
      const input = data => {
        const bytes = Buffer.from(data)
        const p = api.goo_alloc(4 + bytes.length)
        memory().writeUInt32LE(bytes.length, p)
        bytes.copy(memory(), p + 4)
        return p
      }
      const read = p => memory().subarray(p + 4, p + 4 + load(p))
      const text = p => read(p).toString()
      const dict = rows => words(rows.length, ...rows.map(row => words(...row)))
      const view = data => {
        const owner = input([42, ...data, 33])
        return words(data.length, owner, 1, 1)
      }

      const from = Array.from({length: 6000}, (_, i) => String.fromCodePoint(5999 - i))
      from.splice(101, 0, "🦀")
      const to = from.slice().reverse()
      const a = input(from.join("")), b = input(to.join(""))
      const save = api.save(a, b)
      const table = api.text_map(a, b, input("🦀@"))
      api.goo_collect()
      const saved = api.read(save, a)
      assert.equal(text(saved), to.join(""))
      assert.equal(load(table), from.length)
      for (let i = 0; i < from.length; ++i) {
        const row = load(table + 4 + 4 * i)
        const key = from[i].codePointAt(0)
        const value = "🦀@".includes(from[i]) ? "" : to[i]
        assert.equal(load(row), key)
        assert.equal(text(load(row + 4)), value)
        const result = api.lookup(table, key)
        assert.equal(text(result), value)
        api.goo_release(result)
      }
      for (const p of [save, saved, table]) api.goo_release(p)
      api.goo_collect()
      const crab = input("🦀"), sea = input("海")
      const names = dict([[crab, input("xy")], [sea, input("")]])
      const mapped = api.named(names)
      const data = "a".repeat(8191) + "🦀海" + "b".repeat(8191) + "海🦀"
      const out = api.apply(input(data), mapped)
      api.goo_release(mapped)
      api.goo_collect()
      assert.equal(text(out), data.replaceAll("🦀", "xy").replaceAll("海", ""))
      api.goo_release(out)
      api.goo_reset()

      const all = Array.from({length: 256}, (_, i) => i)
      const reverse = all.slice().reverse()
      const source = input(all), target = input(reverse)
      const map = api.binary_map(source, target)
      assert.deepEqual(read(map), Buffer.from(reverse))
      const drop = [0, 42, 255, 42]
      const expected = Buffer.from(all.filter(i => !drop.includes(i)).map(i => 255 - i))
      const copy = api.array(source, map, input(drop))
      const visible = api.visible(view(all), view(reverse), view(drop))
      read(source).fill(0)
      api.goo_release(map)
      api.goo_collect()
      for (const p of [copy, visible]) {
        assert.deepEqual(read(p), expected)
        api.goo_release(p)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      api.goo_reset()

      const limit = 16 * 1024 * 1024
      const large = input("z".repeat(limit + 1))
      const empty = input("")
      const chunk = "🦀".repeat(1024)
      const rules = dict([[120, input(chunk)], [121, empty], [122, large], [-1, large]])
      const exact = api.apply(input("xy".repeat(4096)), rules)
      assert.equal(load(exact), limit)
      assert.equal(read(exact).subarray(-4096).toString(), chunk)
      api.goo_release(exact)
      const shrink = api.apply(large, dict([[122, empty]]))
      assert.equal(text(shrink), "")
      api.goo_release(shrink)
      const full = words(limit + 1, large, 0, 1)
      const short = api.strip(full, input("z"))
      assert.equal(load(short), 0)
      api.goo_release(short)
      const edge = api.strip(words(limit, large, 1, 1), empty)
      assert.equal(load(edge), limit)
      api.goo_release(edge)
      for (const invalid of [
        () => api.apply(input("xy".repeat(4096) + "!"), rules),
        () => api.apply(input("z"), rules),
        () => api.strip(full, empty),
        () => api.raw(empty, empty, empty),
        () => api.binary_map(input("a"), empty),
        () => api.text_map(input("é"), input("ab"), empty),
        () => api.text_map(input([0xed, 0xa0, 0x80]), input("a"), empty),
        () => api.apply(input([0xf0, 0x9f, 0xa6]), rules),
      ]) assert.throws(invalid, WebAssembly.RuntimeError)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn get_default_guards_projected_offsets_and_keeps_returned_lists_alive() {
  let module = binary(include_str!("fixtures/get_default.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const wasm = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(wasm)).exports
      const mem = () => Buffer.from(api.memory.buffer)
      const load = p => mem().readInt32LE(p)
      const words = (...values) => {
        const p = api.goo_alloc(values.length * 4)
        values.forEach((v,i) => mem().writeInt32LE(v, p + i*4))
        return p
      }
      const str = v => {
        const raw = Buffer.from(v)
        const p = api.goo_alloc(raw.length + 4)
        mem().writeInt32LE(raw.length, p)
        raw.copy(mem(), p + 4)
        return p
      }
      const min = -2147483648, max = 2147483647
      const nums = [0, 13, min, 8]
      const xs = words(nums.length, ...nums)
      const keys = new Map([[1, max], [0, 0], [max, 33], [min, -9]])
      const d = words(keys.size, ...Array.from(keys, ([k,v]) => words(k, v)))
      const chars = "a🌙山\u0301"
      const text = str(chars), other = str("end")
      const raw = words(3, str([77, 0, 255, 8, 19]), 1, 1)
      for (const i of [min, -1, 0, 1, 2, 3, 4, 5, max]) {
        assert.equal(api.code(d, i, -47), keys.get(i) ?? -47)
        assert.equal(api.item(xs, i, 8), nums[i] ?? 8)
        const c = api.letter(text, i, other)
        assert.equal(mem().toString("utf8", c + 4, c + 4 + load(c)), [...chars][i] ?? "end")
        api.goo_release(c)
        assert.equal(api.octet(raw, i, min), [0, 255, 8][i] ?? min)
      }
      const size = api.memory.buffer.byteLength
      for (const step of [1, 2, 23, max - 1, max]) {
        const end = Math.floor((max - 1) / step)
        for (const i of [min, -1, 0, 1, end, end + 1, max]) {
          const hit = i >= 0 && i <= end
          const p = api.pair(max, step, i)
          assert.deepEqual([load(p), load(p + 4)], hit ? [step * i, max - 1 - step*i] : [-1, -1])
          api.goo_release(p)
          assert.equal(api.sample(max, 0, step, i, -42), hit ? (end - i)*step : -42)
        }
      }
      assert(api.memory.buffer.byteLength - size < 1024 * 1024)
      const callbacks = [0, 1, 2].map(k => api.save(17, k))
      api.goo_collect()
      const values = callbacks.map(f => api.read(f))
      for (const f of callbacks) api.goo_release(f)
      api.goo_collect()
      assert.deepEqual(values.map(p => Array.from({length: load(p)}, (_,i) => load(p+4+4*i))), [[17, 18], [], [16]])
      for (const p of values) api.goo_release(p)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn from_keys_preserves_order_shares_a_callback_and_releases_the_graph() {
  let module = binary(include_str!("fixtures/from_keys.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const mem = () => Buffer.from(api.memory.buffer)
      const word = p => mem().readInt32LE(p)
      const fields = p => Array.from({length: word(p)}, (_, i) => word(p + 4*i + 4))
      const words = xs => {
        const p = api.goo_alloc(4 * (xs.length + 1))
        mem().writeInt32LE(xs.length, p)
        xs.forEach((x, i) => mem().writeInt32LE(x, p + 4*i + 4))
        return p
      }
      const scalar = x => {
        const p = api.goo_alloc(8)
        mem().writeDoubleLE(x, p)
        return p
      }
      const xs = Array.from({length: 16000}, (_, i) => (i * 41) % 257 - 128)
      const source = words(xs)
      const floats = words([-0, 1.25, 0, Infinity, -Infinity, 1.25].map(scalar))
      const host_blocks = api.goo_live()
      const expected = [...new Set(xs)]
      const counts = api.counts(source, -7)
      const saved = api.save(source, 90)
      api.goo_collect()
      assert.deepEqual(fields(counts).map(word), expected)
      assert(fields(counts).every(row => word(row + 4) === -7))
      assert.deepEqual(fields(saved).map(word), expected)
      assert.equal(new Set(fields(saved).map(row => word(row + 4))).size, 1)
      api.goo_release(counts)
      api.goo_collect()
      const n = 2147483647
      const sparse = api.every(n, n - 5, 3)
      assert.deepEqual(fields(sparse).map(word), [n - 2, 3])
      api.goo_release(sparse)
      const results = expected.map(k => api.apply(saved, k, k))
      api.goo_release(saved)
      api.goo_collect()
      results.forEach((p, i) => {
        assert.deepEqual(fields(p), [90, 91, expected[i]])
        api.goo_release(p)
      })
      const weights = api.weights(floats)
      assert.deepEqual(fields(weights).map(row => mem().readDoubleLE(word(row))), [-0, 1.25, Infinity, -Infinity])
      api.goo_release(weights)
      api.goo_collect()
      assert.equal(api.goo_live(), host_blocks)
      assert.throws(() => api.weights(words([scalar(NaN)])), WebAssembly.RuntimeError)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn dictionary_projections_retain_saved_columns_after_dictionary_release() {
  let module = binary(include_str!("fixtures/dictionary_projections.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const mem = () => Buffer.from(api.memory.buffer)
      const word = p => mem().readInt32LE(p)
      const list = p => Array.from({length: word(p)}, (_, i) => word(p + 4*i + 4))
      const words = xs => {
        const p = api.goo_alloc(4 * (xs.length + 1))
        const buf = mem()
        buf.writeInt32LE(xs.length, p)
        xs.forEach((x, i) => buf.writeInt32LE(x, p + 4*i + 4))
        return p
      }
      const n = 16000
      const keys = Array.from({length: n}, (_,i) => i * 97 % n)
      const values = keys.map((_,i) => i % 7 - 2)
      const ids = words(keys)
      const scores = words(values)
      const host_blocks = api.goo_live()
      const d = api.build(ids, scores)
      api.goo_collect()
      const live = api.goo_live()
      for (const length of [api.key_length, api.value_length, api.entry_length]) {
        assert.equal(length(d), n)
      }
      assert.equal(api.slice_length(d, 4, 7), Math.ceil((n - 4) / 7))
      assert.equal(api.key_at(d, n-1), keys[n-1])
      assert.equal(api.total(d), values.reduce((a,b) => a+b, 0))
      assert.equal(api.tagged(d, keys[n-1]), 1)
      assert.equal(api.recorded(d, values[3], 3, 7), 1)
      assert.equal(api.recorded(d, values[2], 3, 7), 0)
      assert.equal(api.together(d, keys[n-1], values[n-1]), 1)
      assert.equal(api.together(d, keys[n-1], values[n-2]), 0)
      assert.equal(api.first_two(d), values[0] + values[1])
      assert.equal(api.scan(d, 0, 2, keys[20]), values.slice(0,20).reduce(
        (s,x,i) => i%2 ? s : s+Math.max(0,x), 0
      ))
      assert.equal(api.sample(d, 3, 37, 5, -9), values[n-1-37*5])
      assert.equal(api.sample(d, 4, 2147483647, 1, -9), -9)
      api.goo_collect()
      assert.equal(api.goo_live(), live)
      const retained = api.retain(d)
      const f = api.save(d)
      api.goo_release(d)
      api.goo_collect()
      assert.equal(word(retained), n)
      const rows = list(word(retained+4))
      assert.deepEqual(rows.map(word), keys)
      assert.deepEqual(rows.map(p => word(p+4)), values)
      api.goo_release(retained)
      api.goo_collect()
      const pair = api.recall(f)
      api.goo_release(f)
      api.goo_collect()
      assert.deepEqual(list(word(pair)), keys)
      assert.deepEqual(list(word(pair+4)), values)
      api.goo_release(pair)
      api.goo_collect()
      assert.equal(api.goo_live(), host_blocks)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn set_relations_read_compact_ranges_and_keep_captured_sets_alive() {
  let module = binary(include_str!("fixtures/set_relations.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = data => {
        const p = api.goo_alloc(4 * data.length)
        new Int32Array(api.memory.buffer, p, data.length).set(data)
        return p
      }
      const list = xs => words([xs.length, ...xs])
      const check = (p, expected) => {
        api.goo_collect()
        assert.deepEqual([...new Int32Array(api.memory.buffer, p, 3)], expected)
        api.goo_release(p)
      }
      const high = 2147483647, low = -2147483648
      const nums = list([0, 2, high - 1])
      const r = words([high, 0, high, 1])
      const before = api.memory.buffer.byteLength
      check(api.wide(nums, 0, high, 1), [1, 0, 0])
      check(api.wide(nums, 1, high, 2), [0, 0, 1])
      check(api.wide(nums, high, low, low), [0, 0, 1])
      check(api.sample(nums, r, 0, 2), [1, 0, 0])
      check(api.sample(nums, r, 1, 2), [0, 0, 0])
      check(api.sample(nums, r, high, high), [0, 1, 1])
      assert(api.memory.buffer.byteLength - before < 1024 * 1024)

      const d = list([words([0, 11]), words([2, 4]), words([high-1, 3])])
      check(api.mapping(nums, d), [1, 1, 0])
      check(api.column(nums, d, 2), [0, 0, 1])
      const xs = Array.from({length: 16000}, (_, i) => (i * 29) % 509)
      const keys = list(xs)
      const all = list(Array.from({length: 509}, (_, i) => i))
      const extra = list(xs.concat([-1]))
      const repeated = list(Array(2000).fill(1))
      const none = list([-4, -3])
      api.goo_collect()
      const baseline = api.goo_live()
      const f = api.save(keys)
      api.goo_collect()
      for (const [data, expected] of [
        [keys, [1, 1, 0]], [extra, [1, 0, 0]], [repeated, [0, 1, 0]], [none, [0, 0, 1]]
      ]) {
        check(api.lists(all, data), expected)
        check(api.read(f, data), expected)
      }
      check(api.sets(all, all), [1, 1, 0])
      api.goo_release(f)
      api.goo_collect()
      assert.equal(api.goo_live(), baseline)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn keyed_operators_preserve_order_and_captured_entries_after_collection() {
  let module = binary(include_str!("fixtures/keyed_operators.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const word = p => Buffer.from(api.memory.buffer).readInt32LE(p)
      const list = p => Array.from({length: word(p)}, (_, i) => word(p + 4*i + 4))
      const input = xs => {
        const p = api.goo_alloc(4 * (xs.length + 1))
        const buf = new Int32Array(api.memory.buffer, p, xs.length + 1)
        buf[0] = xs.length
        buf.set(xs, 1)
        return p
      }
      const n = 12000
      const a = Array.from({length: n}, (_,i) => i - n/2)
      const b = a.map(i => i + n/2)
      const x = input(a)
      const y = input(b)
      const parts = api.parts(x, y)
      api.goo_collect()
      const union = a.concat(b.slice(n/2))
      const both = b.slice(0,n/2)
      const diff = a.slice(0,n/2)
      const xor = diff.concat(b.slice(n/2))
      assert.deepEqual([0,4,8,12].map(i => list(word(parts+i))), [union,both,diff,xor])
      assert.deepEqual(list(x), a)
      assert.deepEqual(list(y), b)
      const flags = api.compare(x, word(parts))
      assert.deepEqual([0,4,8,12,16,20].map(i => word(flags+i)), [0,1,1,0,0,1])
      api.goo_release(parts)
      api.goo_release(flags)
      const low = -2147483648, high = 2147483647
      const wide = api.wide(input([low, 0, high, 7, 7]), input([0, 7, 9]))
      assert.deepEqual(list(wide), [low, -1, 0, 0, 9, high])
      const first = api.table(x, y)
      const second = api.table(y, x)
      const save = api.save(first, second, 0)
      const merged = api.merge(first, second, -1, 42)
      api.goo_release(first)
      api.goo_release(second)
      api.goo_collect()
      const rows = p => list(p).map(row => [word(row), word(row+4)])
      const pairs = (xs, ys) => xs.map((x,i) => [x,ys[i]])
      const before = new Map(pairs(a,b))
      before.set(-1,42)
      assert.deepEqual(rows(word(merged)), [...before])
      assert.deepEqual(rows(word(merged+4)), [...new Map([...before,...pairs(b,a)])])
      assert.equal(word(merged+8), 0)
      api.goo_release(merged)
      api.goo_collect()
      const out = api.recall(save)
      api.goo_release(save)
      api.goo_collect()
      const read = p => rows(p).map(([k,row]) => [k,list(row)])
      const nested = new Map(pairs(a,b.map(y => [y])))
      nested.set(0,[])
      assert.deepEqual(read(word(out)), [...nested])
      assert.deepEqual(read(word(out+4)), [...new Map([...nested,...pairs(b,a.map(x => [x]))])])
      api.goo_release(out)
      api.goo_reset()
      assert.equal(api.goo_live(),0)
      "#,
    );
  }
}

#[test]
fn binary_operators_append_visible_bytes_and_trace_views_captured_before_an_update() {
  let module = binary(include_str!("fixtures/binary_operators.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const word = p => memory().readUInt32LE(p)
      const input = bytes => {
        const p = api.goo_alloc(bytes.length + 4)
        memory().writeUInt32LE(bytes.length, p)
        bytes.copy(memory(), p+4)
        return p
      }
      const read = p => Buffer.from(memory().subarray(p+4, p+4+word(p)))
      const pair = p => [read(word(p)), read(word(p+4))]
      const view = (p, start, n, ro) => {
        const v = api.goo_alloc(16)
        new Uint32Array(api.memory.buffer, v, 4).set([n, p, start, ro])
        return v
      }
      const prefix = Buffer.from([0, 255, 7])
      const raw = input(prefix)
      const data = Buffer.from("*data*")
      const line = input(data)
      const wide = Buffer.from(Array.from({length: 131329}, (_,i) => i % 256))
      const outer = input(wide)
      const tail = view(outer, 3, wide.length - 5, 1)
      const empty = view(outer, wide.length, 0, 0)
      const suffix = wide.subarray(3, -2)
      const added = api.append(raw, line, tail)
      const decorated = api.decorate(tail, 2, 65541, 3)
      const unchanged = api.append(raw, line, empty)
      api.goo_collect()
      assert.deepEqual(pair(added), [Buffer.concat([prefix, suffix]), Buffer.concat([data, suffix])])
      const piece = suffix.subarray(2, 65541)
      assert.deepEqual(pair(decorated), [">", ".../"].map(x => Buffer.concat([Buffer.from(x), piece])))
      assert.deepEqual(pair(unchanged), [prefix, data])
      assert.notEqual(word(unchanged+4), line)
      const d = api.duplicate(line, 1, 5)
      const old = word(d)
      assert.deepEqual([0,4,8,12].map(i => word(old+i)), [6, line, 0, 0])
      assert.deepEqual(read(word(d+4)), Buffer.from("*data*data"))
      const saved = api.save(line, view(word(d+4), 6, 4, 0))
      for (const p of [added, decorated, unchanged, d]) api.goo_release(p)
      api.goo_collect()
      const result = api.recall(saved)
      api.goo_release(saved)
      api.goo_collect()
      assert.deepEqual(pair(result), [Buffer.from("=data"), Buffer.from("*data*datadata")])
      assert.deepEqual(read(line), data)
      assert.deepEqual(read(outer), wide)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      for (const [start, count] of [[2, 2], [4, 0], [0xffffffff, 1], [1, 0xffffffff]]) {
        const p = input(prefix)
        const bad = view(p, start, count, 1)
        assert.throws(() => api.append(p, p, bad), WebAssembly.RuntimeError)
        api.goo_reset()
      }
      "#,
    );
  }
}

#[test]
fn nominal_union_tags_cross_the_host_boundary_in_declaration_name_order() {
  let pkg = Package::load("tests/fixtures/union_tags").unwrap();
  let program = pkg.check().unwrap_or_else(|e| panic!("{}", pkg.render(&e)));
  let module = wasm::emit(&program).unwrap();
  for engine in ["node", "bun"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const word = p => new DataView(api.memory.buffer).getInt32(p, true)
      const input = (...values) => {
        const p = api.goo_alloc(4 * values.length)
        new Int32Array(api.memory.buffer, p, values.length).set(values)
        return p
      }
      const fields = p => [word(p), word(p+4)]
      const row = p => [word(p), word(word(p+4))]
      for (const tag of [0, 1]) {
        const first = 1 - tag
        const pair = api.tagged(first)
        assert.deepEqual(row(pair), [tag, tag+1])
        const wide = api.widened(pair)
        api.goo_release(pair)
        api.goo_collect()
        assert.deepEqual(row(wide), [tag+1, tag+1])
        assert.equal(api.read(wide), 101 * (tag+1))
        assert.deepEqual(row(api.foreign(first)), [tag, tag+3])
        const nested = api.nested(first)
        assert.deepEqual([word(nested), word(word(word(nested+4)))], [tag, tag+5])
        const event = api.event(first)
        assert.deepEqual([word(event), ...fields(word(event+4))], [tag, 1-tag, tag+7])
        const seat = api.seats(first)
        assert.deepEqual(row(seat), [tag, tag+9])
        assert.equal(api.total(seat), tag ? 30 : 19)
      }
      assert.equal(api.read(input(0, -7)), -7)
      for (const tag of [1, 2, 3]) {
        assert.equal(api.read(input(tag, input(5))), tag * 100 + 5)
      }
      assert.equal(api.total(input(0, input(7))), 17)
      assert.equal(api.total(input(1, input(7))), 27)
      api.goo_reset()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn append_context_keeps_saved_lists_and_view_backing_arrays_alive() {
  let module = binary(include_str!("fixtures/append_context.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const mem = () => Buffer.from(api.memory.buffer)
      const word = p => mem().readUInt32LE(p)
      const read = p => Array.from(mem().subarray(p+4, p+4+word(p)))
      const list = p => Array.from(new Int32Array(api.memory.buffer, p+4, word(p)))
      for (const first of [0, 1, 32, 100, 127, 128, 255]) {
        const last = 255 - first
        const pair = api.packet(first, last)
        api.goo_collect()
        const [a, b] = list(word(pair))
        const v = word(pair+4)
        assert.deepEqual([word(v), word(v+4), word(v+8), word(v+12)], [4, a, 0, 0])
        assert.notEqual(a, b)
        assert.deepEqual(read(a), [103, 111, 111, last])
        assert.deepEqual(read(b), [first, 111, 111, last])
        const result = api.revise(a, 2, first)
        api.goo_collect()
        assert.deepEqual(list(result).map(read), [[103, 111, 111, last, first], [103, 111, first, last, first]])
        assert.deepEqual(read(a), [103, 111, 111, last])
        api.goo_reset()
      }
      const input = api.goo_alloc(16)
      new Int32Array(api.memory.buffer, input, 4).set([3, 0, -2147483648, 5])
      const saved = api.save(input, 6, 2147483647)
      mem().writeInt32LE(77, input+12)
      api.goo_collect()
      const rows = api.recall(saved)
      api.goo_release(saved)
      api.goo_collect()
      assert.deepEqual(list(rows).map(list), [[], [0, -2147483648, 5, 6], [6, 2147483647]])
      api.goo_release(rows)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn extend_copies_prefixes_in_bulk_and_roots_new_rows_across_collections() {
  let module = binary(include_str!("fixtures/extend.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const memory = () => Buffer.from(e.memory.buffer)
      const get = p => memory().readUInt32LE(p)
      const words = (p, n) => Array.from(new Int32Array(e.memory.buffer, p, n))
      const list = p => words(p+4, get(p))
      const bytes = p => Array.from(memory().subarray(p+4, p+4+get(p)))
      const input = values => {
        const p = e.goo_alloc(4 * values.length)
        new Int32Array(e.memory.buffer, p, values.length).set(values)
        return p
      }
      const prefix = input([4, 0x3e6f673c])
      const view = input([2, prefix, 1, 0])
      const a = e.view_in(prefix, view)
      const saved = e.remember(prefix, input([2, 0, 255]))
      memory()[prefix+5] = 32
      e.goo_collect()
      assert.deepEqual(bytes(a), [60, 103, 111, 62, 103, 111])
      const result = e.recall(saved)
      e.goo_release(saved)
      e.goo_release(a)
      e.goo_collect()
      const [one, two] = list(get(result))
      assert.deepEqual(words(get(result+4), 4), [6, one, 0, 0])
      const want = [60, 103, 111, 62, 0, 255]
      assert.deepEqual(bytes(one), want)
      assert.deepEqual(bytes(two), want.concat(want))
      e.goo_release(result)
      e.goo_collect()
      assert.equal(e.goo_live(), 0)
      const huge = input([2147483647, -2147483648, -1, 1])
      const both = e.take_both(huge, input([3, 0, 3, 1]), 2)
      assert.deepEqual(list(both), [-2, -3, 2, 1])
      e.goo_reset()
      const n = 12000
      const points = input([1, input([4, 5])])
      const xs = input([n, ...Array.from({length: n}, (_, i) => i)])
      const ys = input([n, ...Array.from({length: n}, (_, i) => -i)])
      e.goo_collect()
      const fixed = e.goo_live()
      const pairs = e.points(points, xs, ys)
      e.goo_collect()
      assert.equal(e.goo_live(), fixed+n+1)
      assert.equal(get(pairs+4), get(points+4))
      assert.deepEqual(words(get(pairs+4*(n+1)), 2), [n-1, 1-n])
      e.goo_release(pairs)
      e.goo_collect()
      assert.equal(e.goo_live(), fixed)
      e.goo_reset()
      for (const value of [-1, 256, -2147483648]) {
        const empty = input([0])
        assert.throws(() => e.bytes_in(empty, input([2, 1, value])), WebAssembly.RuntimeError)
        e.goo_reset()
      }
      "#,
    );
  }
}

#[test]
fn checked_octets_use_direct_buffers_and_keep_views_alive_on_wasm() {
  let module = binary(include_str!("fixtures/checked_octets.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const memory = () => Buffer.from(e.memory.buffer)
      const get = p => memory().readUInt32LE(p)
      const bytes = p => Array.from(memory().subarray(p+4, p+4+get(p)))
      const input = (...values) => {
        const p = e.goo_alloc(4 * values.length)
        new Int32Array(e.memory.buffer, p, values.length).set(values)
        return p
      }
      const list = (...values) => input(values.length, ...values)
      const integer = n => input(2, n)
      const raw = [0, 65, 128, 255]
      const xs = list(...raw)
      const ys = list(...raw.map(integer))
      const mutable = e.edit(xs)
      const fixed = e.pack(xs)
      const copy = e.duplicate(mutable)
      const immutable = e.fixed(mutable)
      const wide = e.wide(ys)
      const swap = e.swap(ys)
      const saved = e.save(ys, integer(71))
      memory()[xs+4] = memory()[mutable+4] = memory()[get(ys+4)+4] = 99
      e.goo_collect()
      for (const p of [fixed, copy, immutable, wide]) assert.deepEqual(bytes(p), raw)
      assert.deepEqual(bytes(swap), [255, 128, 65, 0])
      for (const p of [fixed, mutable, copy, immutable, wide, swap]) e.goo_release(p)
      const result = e.load(saved)
      e.goo_release(saved)
      e.goo_collect()
      const data = get(result)
      const view = get(result+4)
      const old = get(view+4)
      assert.notEqual(data, old)
      assert.deepEqual(bytes(data), [71, 65, 128, 255])
      assert.deepEqual(bytes(old), raw)
      assert.deepEqual(bytes(get(result+8)), [255, 128, 65, 71])
      const rev = e.window(view, 2)
      assert.deepEqual(bytes(rev), [128, 0])
      e.goo_release(result)
      e.goo_release(rev)
      e.goo_collect()
      assert.equal(e.goo_live(), 0)
      const entries = list(input(integer(1), 65), input(integer(0), 66), input(integer(255), 67))
      assert.deepEqual(bytes(e.labels(entries)), [1, 0, 255])
      assert.deepEqual(bytes(e.signs(entries)), [1, 0, 255])
      assert.deepEqual(bytes(e.row(entries)), [67, 66, 65])
      const all = e.compact(input(256, 0, 256, 1))
      assert.deepEqual(bytes(all), Array.from({length: 256}, (_, i) => 255-i))
      const huge = input(2147483647, 0, 2147483647, 1)
      assert.deepEqual(bytes(e.end(huge, 3)), [2, 1, 0])
      const size = e.memory.buffer.byteLength
      assert.throws(() => e.compact(huge), WebAssembly.RuntimeError)
      assert.equal(e.memory.buffer.byteLength, size)
      e.goo_reset()
      for (const bad of [-1, 256]) {
        const invalid = integer(bad)
        assert.throws(() => e.wide(list(invalid)), WebAssembly.RuntimeError)
        e.goo_reset()
      }
      const large = input(5, 65, 1)
      assert.throws(() => e.change(input(1, 65), 0, large), WebAssembly.RuntimeError)
      e.goo_reset()
      "#,
    );
  }
}

#[test]
fn argument_context_preserves_callbacks_and_their_captured_lists_across_collection() {
  let module = binary(include_str!("fixtures/argument_context.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const list = p => {
        const n = new DataView(api.memory.buffer).getUint32(p, true)
        return Array.from(new Int32Array(api.memory.buffer, p+4, n))
      }
      const samples = [[9, 0, 0], [-6, 17, 1], [17, -9, 11], [-2147483648, 3, 4096]]
      const callbacks = samples.map(args => api.series(...args))
      api.goo_collect()
      for (let i = samples.length - 1; i >= 0; i--) {
        const [first, step, count] = samples[i]
        const a = api.recall(callbacks[i], 2)
        api.goo_collect()
        const b = api.recall(callbacks[i], 3)
        api.goo_release(callbacks[i])
        api.goo_collect()
        assert.deepEqual(list(a), Array.from({length: count}, (_, k) => first + k * step + 2))
        assert.deepEqual(list(b), Array.from({length: count}, (_, k) => first + k * step + 3))
        api.goo_release(a)
        api.goo_release(b)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn iterable_join_copies_visible_wasm_bytes_and_traces_retained_results() {
  let module = binary(include_str!("fixtures/join.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const memory = () => Buffer.from(e.memory.buffer)
      const get = p => memory().readUInt32LE(p)
      const data = p => memory().subarray(p + 4, p + 4 + get(p))
      const raw = x => {
        const src = Buffer.from(x)
        const p = e.goo_alloc(4 + src.length)
        memory().writeUInt32LE(src.length, p)
        src.copy(memory(), p + 4)
        return p
      }
      const input = (...xs) => {
        const p = e.goo_alloc(4 * xs.length)
        new Int32Array(e.memory.buffer, p, xs.length).set(xs)
        return p
      }
      const list = (...xs) => input(xs.length, ...xs)
      const text = raw("A🌿é\0中")
      const sep = raw("·")
      const owner = raw([120, 0, 65, 122])
      const mark = raw([255])
      const divider = raw(":")
      const view = input(2, owner, 1, 0)
      const empty = input(0, owner, 4, 0)
      const parts = list(input(0, mark), input(1, owner), input(2, view))
      const all = e.chars(text, sep)
      const stripe = e.stripe(text, 2, sep)
      const joined = e.views(list(empty, view, view), input(1, raw("[:]"), 1, 1))
      const result = e.window(parts, raw("-"), 2)
      const direct = e.chunks(mark, owner, view)
      const mixed = e.mixed(parts, divider)
      const saved = e.save(text, parts, divider)
      memory()[owner + 5] = memory()[divider + 4] = 88
      e.goo_collect()
      assert.equal(data(all).toString(), "A·🌿·e·́·\0·中")
      assert.equal(data(stripe).toString(), "中·́·🌿")
      assert.equal(data(joined).toString(), ":\0A:\0A")
      assert.equal(data(result).toString(), "\0A-x\0Az")
      for (const p of [direct, mixed]) {
        assert.deepEqual([...data(p)], [255, 58, 120, 0, 65, 122, 58, 0, 65])
      }
      memory()[direct + 4] = 0
      assert.equal(data(mixed)[0], 255)
      for (const p of [all, stripe, joined, result, direct, mixed]) e.goo_release(p)
      e.goo_collect()
      const retained = e.load(saved)
      e.goo_release(saved)
      e.goo_collect()
      assert.equal(data(get(retained)).toString(), "A·🌿·e·́·\0·中")
      assert.deepEqual([...data(get(retained + 4))], [255, 58, 120, 0, 65, 122, 58, 0, 65])
      e.goo_release(retained)
      e.goo_collect()
      assert.equal(e.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn byte_literal_transforms_keep_views_and_nested_wasm_arrays_alive() {
  let module = binary(include_str!("fixtures/binary_context.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const memory = () => Buffer.from(e.memory.buffer)
      const get = p => memory().readUInt32LE(p)
      const data = p => memory().subarray(p + 4, p + 4 + get(p))
      const raw = x => {
        const src = Buffer.from(x)
        const p = e.goo_alloc(4 + src.length)
        memory().writeUInt32LE(src.length, p)
        src.copy(memory(), p + 4)
        return p
      }
      const input = (...xs) => {
        const p = e.goo_alloc(4 * xs.length)
        new Int32Array(e.memory.buffer, p, xs.length).set(xs)
        return p
      }
      const read = p => data(p).toString("latin1")
      const fields = p => Array.from({ length: get(p) }, (_, i) => read(get(p + 4 + i * 4)))
      const owner = raw("[ ab,c ]")
      const view = input(6, owner, 1, 0)
      const upper = e.clean(view)
      const row = e.fields(view)
      const tag = e.header(view)
      const name = e.key(view)
      const part = e.field(view)
      const saved = e.save(view)
      assert.equal(read(owner), "[ ab,c ]")
      memory()[owner + 6] = 90
      e.goo_collect()
      assert.equal(read(upper), "AB,C")
      assert.deepEqual(fields(row), ["id", " ab", "c "])
      assert.deepEqual([0, 4, 8].map(i => read(get(tag + i))), ["name", "=", " ab,c "])
      assert.equal(read(name), "Id")
      assert.equal(read(part), " ab,c ")
      for (const p of [upper, row, tag, name, part]) e.goo_release(p)
      e.goo_collect()
      const retained = e.load(saved)
      e.goo_release(saved)
      e.goo_collect()
      const label = get(retained)
      const before = get(retained + 4)
      const backing = get(before + 4)
      assert.equal(read(label), "- ab,c .")
      assert.notEqual(backing, label)
      assert.equal(get(before), 8)
      assert.equal(get(before + 8), 0)
      assert.equal(get(before + 12), 0)
      assert.equal(read(backing), "+ ab,c .")
      assert.deepEqual(fields(get(retained + 8)), ["id", " ab,c "])
      e.goo_release(retained)
      e.goo_collect()
      assert.equal(e.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn selected_closures_retain_only_their_captured_values() {
  let module = binary(include_str!("fixtures/literal_selection.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const small = api.choose(1, 0)
      api.goo_collect()
      const live = api.goo_live()
      assert(live > 0)
      const large = api.choose(16000, 11999)
      api.goo_collect()
      assert.equal(api.goo_live(), 2 * live)
      assert.equal(api.recall(large, 1), 11999 + 68)
      assert.equal(api.recall(small, 0), 65)
      api.goo_release(small)
      api.goo_collect()
      assert.equal(api.goo_live(), live)
      assert.equal(api.recall(large, 0), 11999 + 67)
      api.goo_release(large)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn dictionary_lookup_retains_only_the_selected_method_and_its_receiver() {
  let module = binary(include_str!("fixtures/dictionary_lookups.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const small = api.choose(1, 0)
      api.goo_collect()
      const live = api.goo_live()
      assert(live > 0)
      const hit = api.choose(16000, 12345)
      const miss = api.choose(16000, -1)
      const shared = api.share(16000, 17)
      api.goo_collect()
      assert.equal(api.goo_live(), 4 * live)
      assert.equal(api.recall(hit, 0), 12345 + 65)
      assert.equal(api.recall(miss, 0), 121)
      assert.equal(api.recall(shared, 1), 16000 + 66)
      for (const f of [small, miss, shared]) api.goo_release(f)
      api.goo_collect()
      assert.equal(api.goo_live(), live)
      assert.equal(api.recall(hit, 1), 12345 + 66)
      api.goo_release(hit)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn ascii_escapes_all_scalars_and_keeps_converted_text_alive() {
  let module = binary(include_str!("fixtures/ascii_display.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const write = (p, text) => {
        const buf = memory()
        buf.writeUInt32LE(buf.write(text, p + 4, "utf8"), p)
        return p
      }
      const read = p => {
        const buf = memory()
        const text = buf.toString("utf8", p + 4, p + 4 + buf.readUInt32LE(p))
        api.goo_release(p)
        return text
      }
      const escape = c => {
        const n = c.codePointAt(0)
        if (n < 128) return c
        const hex = n.toString(16)
        if (n <= 255) return "\\x" + hex.padStart(2, "0")
        if (n <= 65535) return "\\u" + hex.padStart(4, "0")
        return "\\U" + hex.padStart(8, "0")
      }
      const p = api.goo_alloc(8192 * 4 + 4)
      const baseline = api.goo_live()
      for (let start = 0; start < 0x110000; start += 8192) {
        let input = ""
        for (let n = start; n < start + 8192; n++) {
          if (n < 0xd800 || n >= 0xe000) input += String.fromCodePoint(n)
        }
        write(p, input)
        const expected = Array.from(read(api.quoted(p)), escape).join("")
        assert.equal(read(api.escape(p)), expected)
      }
      const held = Array.from({length: 512}, (_, i) => api.saved(write(p, "雪🌙" + i)))
      api.goo_collect()
      for (const [i, fn] of held.entries()) {
        assert.equal(read(api.read(fn)), '"\\u96ea\\U0001f319' + i + '"')
        api.goo_release(fn)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), baseline)
      const edge = "🌙".repeat(1677721) + "ABCD"
      const large = write(api.goo_alloc(Buffer.byteLength(edge) + 5), edge)
      assert.equal(api.size(large), 1 << 24)
      assert.equal(read(api.clipped(large)), '"\\U0')
      for (const fn of [api.size, api.clipped]) {
        api.goo_reset()
        const extra = write(api.goo_alloc(Buffer.byteLength(edge) + 5), edge + "x")
        assert.throws(() => fn(extra), WebAssembly.RuntimeError)
      }
      "#,
    );
  }
}

#[test]
fn inclusive_slices_keep_their_views_and_selected_values_after_collection() {
  let module = binary(include_str!("fixtures/inclusive_slices.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const memory = () => Buffer.from(api.memory.buffer)
      const word = p => memory().readInt32LE(p)
      const words = (p, n) => Array.from({length: n}, (_, i) => word(p + 4 * i))
      const text = p => memory().toString("utf8", p + 4, p + 4 + word(p))
      const data = s => {
        const p = api.goo_alloc(4 + s.length)
        memory().writeInt32LE(s.length, p)
        memory().write(s, p + 4, "ascii")
        return p
      }
      const input = "012345"
      const original = data(input)
      const chars = Array.from("A月🌙éΣZ")
      for (let first = 0; first < 6; first++) {
        for (let last = first; last < 6; last++) {
          const end = last + 1
          const n = end - first
          const p = api.window(first, last)
          api.goo_collect()
          const [s, raw, buf, view, nums, rows] = words(p, 6)
          assert.equal(text(s), chars.slice(first, end).join(""))
          assert.equal(text(raw), input.slice(first, end))
          assert.equal(text(buf), text(raw))
          const [size, owner, offset, readonly] = words(view, 4)
          assert.deepEqual([size, text(owner), offset, readonly], [n, "_012345_", 1 + first, 1])
          assert.deepEqual(words(nums, 4), [n, 18 - 3 * first, end === 6 ? 1 : 18 - 3 * end, -3])
          assert.deepEqual(words(rows, n + 1), [n, ...[11, 9, 7, 5, 3, 1].slice(first, end)])
          api.goo_release(p)
          for (const items of ["", "a", "longer text"]) {
            const q = data(items)
            const result = api.replace(original, first, last, q)
            assert.equal(text(result), input.slice(0, first) + items + input.slice(end))
            assert.equal(text(original), input)
            api.goo_release(result)
            api.goo_release(q)
          }
        }
      }
      api.goo_release(original)
      const held = Array.from({length: 256}, (_, i) => api.saved(i))
      api.goo_collect()
      for (const [i, fn] of held.entries()) {
        const p = api.read(fn)
        const [view, rows] = words(p, 2)
        const [size, owner, offset, readonly] = words(view, 4)
        assert.deepEqual([size, text(owner), offset, readonly], [String(i).length, "(" + i + ")", 1, 0])
        assert.deepEqual(words(rows + 4, word(rows)).map(text), ["first", String(i), "new " + i, "last"])
        api.goo_release(p)
        api.goo_release(fn)
      }
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      for (const [lo, hi] of [[-1, 0], [0, -1], [2, 1], [0, 6], [6, 6], [0, 2147483647], [-2147483648, 0]]) {
        assert.throws(() => api.window(lo, hi), WebAssembly.RuntimeError)
        api.goo_reset()
        assert.throws(() => api.replace(data(input), lo, hi, data("")), WebAssembly.RuntimeError)
        api.goo_reset()
      }
      "#,
    );
  }
}

#[test]
fn bounded_ranges_use_four_words_and_survive_collection() {
  let module = binary(include_str!("fixtures/range_expressions.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const words = (p, n) => Array.from(new Int32Array(api.memory.buffer, p, n))
      const low = -2147483648
      const high = 2147483647
      const start = api.memory.buffer.byteLength
      for (const a of [low, low+1, -5, -1, 0, 3, high-1, high]) {
        for (const b of [low, -1, 0, 1, high-2, high-1, high]) {
          for (const [make, stop] of [[api.open_end, b], [api.closed_end, b+1]]) {
            const n = Math.max(0, stop-a)
            if (stop > high || n > high) {
              assert.throws(() => make(a, b), WebAssembly.RuntimeError)
              api.goo_reset()
              continue
            }
            const r = make(a, b)
            api.goo_collect()
            assert.deepEqual(words(r, 4), [n, a, stop, 1])
            const exact = BigInt(n) * BigInt(a+stop-1) / 2n
            assert.equal(api.total(r), Number(BigInt.asIntN(32, exact)))
            api.goo_release(r)
            api.goo_collect()
            assert.equal(api.goo_live(), 0)
          }
        }
      }
      assert(api.memory.buffer.byteLength - start < 1024 * 1024)
      const list = api.intervals(12000)
      api.goo_collect()
      const [length, ...items] = words(list, 12001)
      assert.equal(length, 12000)
      for (const [i, p] of items.entries()) {
        assert.deepEqual(words(p, 4), [4, i, i+4, 1])
      }
      api.goo_release(list)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn indexed_tuple_fields_keep_the_packed_layout_and_survive_collection() {
  let module = binary(include_str!("fixtures/tuple_sequences.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const bytes = require("node:fs").readFileSync("program.wasm")
      const api = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports
      const words = (p, n) => Array.from(new Int32Array(api.memory.buffer, p, n))
      const text = p => new TextDecoder().decode(new Uint8Array(api.memory.buffer, p+4, words(p, 1)[0]))
      const values = [-2147483648, 2147483647, 4, 5]
      for (const i of [-2147483648, -1, 4, 2147483647]) {
        const data = api.make(...values)
        assert.equal(api.safe(data, i), -1)
        assert.throws(() => api.at(data, i), WebAssembly.RuntimeError)
        api.goo_reset()
      }
      const data = api.make(...values)
      assert.deepEqual(words(data, 4), values)
      assert.equal(api.size(data), 4)
      for (const [i, x] of values.entries()) {
        assert.equal(api.at(data, i), x)
        assert.equal(api.safe(data, i), x)
      }
      assert.equal(api.sum_tail(data), -2147483640)
      const part = api.cut(data)
      const saved = api.backwards(data)
      api.goo_release(data)
      api.goo_collect()
      assert.deepEqual(words(saved, 5), [4, ...values.slice().reverse()])
      assert.deepEqual(words(part, 3), [2, values[1], values[2]])
      api.goo_release(saved)
      api.goo_release(part)
      const rows = api.split_rows(12000)
      api.goo_collect()
      const [length, ...addresses] = words(rows, 12001)
      assert.equal(length, 12000)
      for (const [i, p] of addresses.entries()) {
        assert.deepEqual(words(p, 3).map(text), ["a"+i, "=", "b"+i])
      }
      const field = api.select(rows, 7777, 2)
      api.goo_release(rows)
      api.goo_collect()
      assert.equal(text(field), "b7777")
      api.goo_release(field)
      api.goo_collect()
      assert.equal(api.goo_live(), 0)
      "#,
    );
  }
}

#[test]
fn sequence_insert_keeps_the_first_list_and_array_alive_through_a_saved_call() {
  let module = binary(include_str!("fixtures/insert.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const mem = () => Buffer.from(e.memory.buffer)
      const word = p => mem().readUInt32LE(p)
      const words = (p, n) => Array.from(new Int32Array(e.memory.buffer, p, n))
      const list = p => words(p + 4, word(p))
      const data = p => Array.from(mem().subarray(p + 4, p + 4 + word(p)))
      const xs = e.goo_alloc(16)
      const raw = e.goo_alloc(7)
      const base = e.goo_live()
      for (const pos of [-2147483648, -4, -2, -1, 0, 1, 3, 4, 2147483647]) {
        const items = [-2147483648, 0, 2147483647]
        const bytes = [0, 127, 255]
        new Int32Array(e.memory.buffer, xs, 4).set([3, ...items])
        mem().writeUInt32LE(3, raw)
        mem().set(bytes, raw + 4)
        const saved = e.remember(xs, raw, pos, 17, 128)
        assert.deepEqual(list(xs), items)
        assert.deepEqual(data(raw), bytes)
        mem().fill(0, xs, xs + 16)
        mem().fill(0, raw, raw + 7)
        e.goo_collect()
        const result = e.revise(saved, -1, -9, 3)
        e.goo_release(saved)
        e.goo_collect()
        const [first, buffer, view, last, revised] = words(result, 5)
        assert.equal(new Set([xs, raw, first, buffer, view, last, revised]).size, 7)
        items.splice(pos, 0, 17)
        bytes.splice(pos, 0, 128)
        assert.deepEqual(list(first), items)
        assert.deepEqual(data(buffer), bytes)
        assert.deepEqual(words(view, 4), [4, buffer, 0, 0])
        items.splice(-1, 0, -9)
        bytes.splice(-1, 0, 3)
        assert.deepEqual(list(last), items)
        assert.deepEqual(data(revised), bytes)
        e.goo_release(result)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      "#,
    );
  }
}

#[test]
fn tuple_concatenation_traces_both_halves_after_the_sources_are_released() {
  let module = binary(include_str!("fixtures/tuple_add.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const read = (p, n) => Array.from(words(p, n))
      const pair = e.goo_alloc(8)
      const base = e.goo_live()
      for (const n of [0, 1, 127, 255]) {
        const start = e.prefix(n)
        const end = e.suffix(read(start, 2)[1], 5)
        const fields = read(start, 2).concat(read(end, 2))
        const joined = e.join(start, end)
        assert.equal(new Set([start, end, joined]).size, 3)
        e.goo_release(start)
        e.goo_release(end)
        words(pair, 2).set([n, -n])
        const duplicate = e.duplicate(pair)
        words(pair, 2).fill(0)
        e.goo_collect()
        assert.deepEqual(read(duplicate, 4), [n, 0 - n, n, 0 - n])
        assert.deepEqual(read(joined, 4), fields)
        assert.equal(e.read(joined), 2 * n + 5 + 66)
        e.goo_release(joined)
        e.goo_release(duplicate)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      "#,
    );
  }
}

#[test]
fn inferred_keyed_updates_retain_traced_snapshots_and_views() {
  let module = binary(include_str!("fixtures/keyed_updates.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const fs = require("node:fs")
      const code = fs.readFileSync("program.wasm")
      const module_bytes = new WebAssembly.Module(code)
      assert.deepEqual(WebAssembly.Module.imports(module_bytes), [])
      const e = new WebAssembly.Instance(module_bytes).exports
      const cases = [[1, 2, 3, 0], [2, 2, 3, 2], [1, 2, 1, 2], [-2147483648, 2147483647, 0, 5]]
      const words = (p, n) => Array.from(new Int32Array(e.memory.buffer, p, n))
      const word = p => new Int32Array(e.memory.buffer, p, 1)[0]
      const list = p => words(p + 4, word(p))
      const bytes = p => Buffer.from(e.memory.buffer, p + 4, word(p)).toString("ascii")
      const table = (p, load) => list(p).map(q => [word(q), load(word(q + 4))])
      const members = (xs, skip) => [...new Set(xs)].filter(x => x !== skip).sort((a, b) => a - b)
      const base = e.goo_live()
      for (const [a, b, c, skip] of cases) {
        const read = e.remember(a, b, c, skip)
        e.goo_collect()
        const row = e.recall(read)
        e.goo_release(read)
        e.goo_collect()
        const [first, second, active, frozen] = words(row, 4)
        const before = new Map([[a, [a, b]], [b, [b, c]]])
        const after = new Map(before)
        after.set(a, [c, a])
        after.set(c, [c, b])
        after.delete(skip)
        assert.notEqual(first, second)
        assert.deepEqual(table(first, list), [...before])
        assert.deepEqual(table(second, list), [...after])
        if (![a, c, skip].includes(b)) {
          const previous = new Map(table(first, x => x))
          const current = new Map(table(second, x => x))
          assert.equal(previous.get(b), current.get(b))
        }
        assert.deepEqual(list(active), members([a, b, c], skip))
        assert.deepEqual(list(frozen), members([c, a], skip))
        const packets = e.packets(a, b)
        e.goo_collect()
        const [original, view, latest] = words(packets, 3)
        const expected = new Map([[a, "go"], [b, "hi"]])
        assert.deepEqual(table(original, bytes), [...expected])
        const start = new Map(table(original, x => x)).get(a)
        assert.deepEqual(words(view, 4), [2, start, 0, 0])
        expected.set(a, "ok")
        assert.deepEqual(table(latest, bytes), [...expected])
        const end = new Map(table(latest, x => x)).get(a)
        assert.notEqual(start, end)
        e.goo_release(packets)
        e.goo_release(row)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      "#,
    );
  }
}

#[test]
fn sequence_removal_traces_copies_and_retains_original_views() {
  let module = binary(include_str!("fixtures/sequence_remove.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => Array.from(new Int32Array(e.memory.buffer, p, n))
      const length = p => words(p, 1)[0]
      const list = p => words(p + 4, length(p))
      const bytes = p => Array.from(new Uint8Array(e.memory.buffer, p + 4, length(p)))
      const allocate = data => {
        const p = e.goo_alloc((data.length + 1) * 4)
        new Int32Array(e.memory.buffer, p, data.length + 1).set([data.length, ...data])
        return p
      }
      const a = allocate([1])
      const b = allocate([2])
      const c = allocate([1])
      const host = allocate([a, b, c])
      const probe = allocate([1])
      const base = e.goo_live()
      const nested = e.nested(host, probe)
      e.goo_collect()
      assert.deepEqual(list(nested), [b, c])
      assert.deepEqual(list(host), [a, b, c])
      e.goo_release(nested)
      for (const key of [1, 2, 3, 255]) {
        const read = e.save(1, 2, 3, key)
        e.goo_collect()
        const row = e.recall(read)
        e.goo_release(read)
        e.goo_collect()
        const [first, second] = words(row, 2)
        assert.notEqual(first, second)
        assert.deepEqual(list(first), [1, 2, 3, 1])
        const expected = list(first)
        if (expected.includes(key)) expected.splice(expected.indexOf(key), 1)
        assert.deepEqual(list(second), expected)
        e.goo_release(row)
        const packet = e.packet(1, 2, key)
        e.goo_collect()
        const [src, view, out] = words(packet, 3)
        assert.notEqual(src, out)
        assert.deepEqual(words(view, 4), [3, src, 0, 0])
        assert.deepEqual(bytes(src), [1, 2, 1])
        assert.deepEqual(bytes(out), key === 1 ? [2, 1] : key === 2 ? [1, 1] : [1, 2, 1])
        e.goo_release(packet)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      "#,
    );
  }
}

#[test]
fn tuple_repeat_traces_each_field_after_the_source_is_released() {
  let module = binary(include_str!("fixtures/tuple_repeat.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const read = (p, n) => Array.from(words(p, n))
      const input = e.goo_alloc(8)
      const base = e.goo_live()
      for (const n of [0, 1, 127, 255]) {
        words(input, 2).set([n, 0 - n])
        const same = e.once(input)
        assert.equal(same, input)
        e.goo_release(same)
        const copy = e.double(input)
        words(input, 2).fill(0)
        const part = e.phrase(n, 5)
        const fields = read(part, 4)
        const repeated = e.play(part)
        assert.notEqual(repeated, part)
        e.goo_release(part)
        e.goo_collect()
        assert.deepEqual(read(copy, 4), [n, 0 - n, n, 0 - n])
        assert.deepEqual(read(repeated, 12), fields.concat(fields, fields))
        assert.equal(e.read(repeated), 2 * n + 5 + 66)
        e.goo_release(repeated)
        e.goo_release(copy)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      "#,
    );
  }
}

#[test]
fn tuple_rest_keeps_the_captured_fields_alive_after_collection() {
  let module = binary(include_str!("fixtures/tuple_rest.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const read = (p, n) => Array.from(words(p, n))
      const input = e.goo_alloc(16)
      const base = e.goo_live()
      for (const n of [0, 1, 127, 255]) {
        const ticket = e.ticket(n, 5)
        const fields = read(ticket, 6)
        const whole = e.whole(ticket)
        assert.equal(whole, ticket)
        e.goo_release(whole)
        const body = e.contents(ticket)
        const label = e.label(ticket)
        assert.equal(new Set([ticket, body, label]).size, 3)
        e.goo_release(ticket)
        e.goo_collect()
        assert.deepEqual(read(body, 4), fields.slice(1, 5))
        assert.deepEqual(read(label, 1), fields.slice(5))
        assert.equal(e.read(body), 2 * n + 5 + 66)
        e.goo_release(body)
        e.goo_release(label)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      for (const row of [[0, 0, 2, 3], [1, 0, 2, 3], [1, 1, 2, 3]]) {
        words(input, 4).set(row)
        const pair = e.choose(input)
        words(input, 4).fill(0)
        const start = row[0] === 0 ? 1 : row[1] === 0 ? 2 : 0
        assert.deepEqual(read(pair, 2), row.slice(start, start + 2))
        e.goo_release(pair)
      }
      e.goo_collect()
      assert.equal(e.goo_live(), base)
      "#,
    );
  }
}

#[test]
fn reduce_keeps_the_selected_entry_rooted_after_its_list_is_released() {
  let module = binary(include_str!("fixtures/reduce.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const read = (p, n) => Array.from(words(p, n))
      const input = e.goo_alloc(24)
      const base = e.goo_live()
      for (const xs of [[], [0], [8, 3, 2]]) {
        words(input, 6).set([xs.length, ...xs])
        const result = e.subtract(input)
        const want = xs.length ? [0, xs.reduce((a, b) => a - b)] : [1]
        assert.deepEqual(read(result, want.length), want)
        e.goo_release(result)
      }
      words(input, 6).set([5, 3, 1, 5, 8, 1])
      const digest = e.digest(input, 0, 2, 3)
      const [tag, pair] = read(digest, 2)
      assert.equal(tag, 0)
      assert.deepEqual(read(pair, 2), [1, 1119])
      e.goo_release(digest)
      const sum = e.total(100000)
      assert.deepEqual(read(sum, 2), [0, 704982704])
      e.goo_release(sum)
      for (const n of [0, 1, 5, 10000]) {
        const rows = e.entries(n, 100)
        const result = e.choose(rows)
        const winner = Math.min(n - 1, 6)
        const entry = n ? read(rows, winner + 2)[winner + 1] : 0
        e.goo_release(rows)
        e.goo_collect()
        if (n === 0) {
          assert.deepEqual(read(result, 1), [1])
        } else {
          assert.deepEqual(read(result, 2), [0, entry])
          assert.equal(e.read(entry), 165 + 2 * winner)
        }
        e.goo_release(result)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      "#,
    );
  }
}

#[test]
fn scan_keeps_views_and_captures_reachable_through_the_history() {
  let module = binary(include_str!("fixtures/scan.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const read = (p, n) => Array.from(words(p, n))
      const list = p => read(p + 4, words(p, 1)[0])
      const input = e.goo_alloc(24)
      const base = e.goo_live()
      words(input, 6).set([5, 3, 1, 5, 8, 1])
      const totals = e.totals(input, 4)
      const trail = e.trail(input, 0, 2, 3)
      words(input, 6).fill(0)
      e.goo_collect()
      assert.deepEqual(list(totals), [4, 7, 8, 13, 21, 22])
      assert.deepEqual(list(trail).map(p => read(p, 2)), [[0, 1], [-5, 32], [-8, 997], [-9, 30910]])
      e.goo_release(totals)
      e.goo_release(trail)
      for (const n of [0, 1, 10000]) {
        const history = e.log_entries(n, 70)
        e.goo_collect()
        const entries = list(history)
        assert.equal(entries.length, n + 1)
        for (const [j, p] of entries.entries()) {
          assert.equal(words(p, 1)[0], j)
          assert.equal(e.read(p), j + 135 + j % 256)
        }
        e.goo_release(history)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      "#,
    );
  }
}

#[test]
fn predicate_window_results_retain_their_entries_after_collection() {
  let module = binary(include_str!("fixtures/predicate_windows.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const read = (p, n) => Array.from(words(p, n))
      const list = p => read(p + 4, words(p, 1)[0])
      const input = e.goo_alloc(32)
      const base = e.goo_live()
      words(input, 5).set([4, 1, 2, 7, 3])
      const pair = e.split(input, 4)
      words(input, 8).set([7, 5, 6, 0, 7, 8, 9, 3])
      const selected = e.picked(input, 0, 2, 4, 6)
      words(input, 8).fill(0)
      const page = e.page(2147483647)
      e.goo_collect()
      assert.deepEqual(read(pair, 2).map(list), [[1, 2], [7, 3]])
      assert.deepEqual(list(selected).map(p => read(p, 2)), [[5, 8]])
      assert.deepEqual(list(page), [4, 5, 6])
      for (const p of [pair, selected, page]) e.goo_release(p)
      for (const [n, cut] of [[0, 1], [1, 0], [2, 2], [10000, 7999]]) {
        const rows = e.entries(n, 70)
        const original = list(rows)
        const a = e.before(rows, cut)
        const b = e.after(rows, cut)
        e.goo_release(rows)
        e.goo_collect()
        assert.deepEqual(list(a), original.slice(0, cut))
        assert.deepEqual(list(b), original.slice(cut))
        for (const [j, p] of original.entries()) {
          assert.equal(e.read(p), j + 135 + j % 256)
        }
        e.goo_release(a)
        e.goo_release(b)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      "#,
    );
  }
}

#[test]
fn tuple_arguments_keep_projected_fields_live_after_releasing_the_source() {
  let module = binary(include_str!("fixtures/tuple_arguments.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const read = (p, n) => Array.from(words(p, n))
      const input = e.goo_alloc(16)
      const base = e.goo_live()
      words(input, 4).set([3, 1, 5, 3])
      const steps = e.running(input, 10)
      const snapshots = e.snapshots(12, 7)
      assert.deepEqual(read(steps, 5), [4, 10, 11, 16, 19])
      assert.deepEqual(read(snapshots, 5), [12, 7, 19, 7, 12])
      e.goo_release(steps)
      e.goo_release(snapshots)
      for (const i of [0, 17, 255, 256, 9000]) {
        const row = e.entry(i, 20)
        const moved = e.move_by(row, 10)
        const parts = read(row, 3)
        e.goo_release(row)
        e.goo_collect()
        assert.deepEqual(read(moved, 3), [i + 10, parts[1], parts[2]])
        assert.equal(e.read(moved), i + 95 + i % 256)
        e.goo_release(moved)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      e.goo_release(input)
      "#,
    );
  }
}

#[test]
fn pairwise_keeps_shared_entries_reachable_after_the_input_is_released() {
  let module = binary(include_str!("fixtures/pairwise.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const read = (p, n) => Array.from(new Int32Array(e.memory.buffer, p, n))
      const list = p => read(p + 4, read(p, 1)[0])
      const base = e.goo_live()
      assert.equal(e.count(2147483647), 2147483646)
      const pairs = e.final_pairs(4)
      assert.deepEqual(list(pairs).map(p => read(p, 2)), [[2, 3], [1, 2], [0, 1]])
      e.goo_release(pairs)
      for (const n of [0, 1, 2, 10000]) {
        const rows = e.entries(n, 17)
        const saved = list(rows)
        const result = e.neighbors(rows)
        e.goo_release(rows)
        e.goo_collect()
        const values = list(result)
        assert.equal(values.length, Math.max(0, n - 1))
        for (const [i, pair] of values.entries()) {
          const [a, b] = read(pair, 2)
          assert.equal(a, saved[i])
          assert.equal(b, saved[i + 1])
          assert.equal(e.read(a), 82 + i + i % 256)
          assert.equal(e.read(b), 83 + i + (i + 1) % 256)
        }
        e.goo_release(result)
        e.goo_collect()
        assert.equal(e.goo_live(), base)
      }
      "#,
    );
  }
}
#[test]
fn tuple_truth_keeps_closures_and_handles_large_direct_traversals() {
  let module = binary(include_str!("fixtures/tuple_truth.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const read = (p, n) => Array.from(new Int32Array(e.memory.buffer, p, n))
      const list = p => read(p + 4, read(p, 1)[0])
      const base = e.goo_live()
      for (const n of [0, 1, 2, 2147483647]) {
        assert.equal(e.has_pair(n), Number(n > 1))
        assert.equal(e.every_pair(n), 1)
        assert.equal(e.has_rows(n), Number(n > 1))
      }
      const fields = e.fields(0, 0)
      assert.deepEqual(read(fields, 3), [1, 0, 0])
      e.goo_release(fields)
      const rows = e.visits(10000)
      const saved = list(rows)
      const kept = e.keep(rows)
      e.goo_release(rows)
      e.goo_collect()
      assert.deepEqual(list(kept), saved)
      for (const [i, row] of saved.entries()) {
        assert.equal(e.matches_visit(row, i), 1)
        assert.equal(e.matches_visit(row, i + 1), 0)
      }
      e.goo_release(kept)
      e.goo_collect()
      assert.equal(e.goo_live(), base)
      "#,
    );
  }
}

#[test]
fn unzip_keeps_column_members_reachable_after_releasing_rows() {
  let module = binary(include_str!("fixtures/unzip.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const read = (p, n) => Array.from(new Int32Array(e.memory.buffer, p, n))
      const list = p => read(p + 4, read(p, 1)[0])
      const base = e.goo_live()
      const empty = e.indices(0)
      const [a, b] = read(empty, 2)
      assert.notEqual(a, b)
      assert.deepEqual([list(a), list(b)], [[], []])
      e.goo_release(empty)
      const edges = e.edges(2147483647)
      assert.deepEqual(read(edges, 2).map(list), [[2147483645, 2147483644], [2147483646, 2147483645]])
      e.goo_release(edges)
      const rows = e.records(10000, 5)
      const saved = list(rows).map(p => read(p, 3))
      const result = e.separate(rows)
      e.goo_release(rows)
      e.goo_collect()
      const columns = read(result, 3).map(list)
      assert.deepEqual(columns.map(c => c.length), [10000, 10000, 10000])
      for (const [i, row] of saved.entries()) {
        assert.deepEqual(columns.map(c => c[i]), row)
        assert.equal(e.score(result, i), 2 * i + 5)
      }
      e.goo_release(result)
      e.goo_collect()
      assert.equal(e.goo_live(), base)
      const bytes = e.memory.buffer.byteLength
      assert.throws(() => e.indices(2097153), WebAssembly.RuntimeError)
      assert.equal(e.memory.buffer.byteLength, bytes)
      "#,
    );
  }
}

#[test]
fn flatten_keeps_stored_closures_and_bounds_expansion_before_each_group() {
  let module = binary(include_str!("fixtures/flatten.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const read = (p, n) => Array.from(new Int32Array(e.memory.buffer, p, n))
      const list = p => read(p + 4, read(p, 1)[0])
      const base = e.goo_live()
      const groups = e.batches(10000, 31, 5)
      const saved = list(groups).flatMap(list)
      const entries = e.collect(groups)
      e.goo_release(groups)
      e.goo_collect()
      assert.deepEqual(list(entries), saved)
      for (const [i, p] of saved.entries()) {
        assert.equal(e.score(p), 2 * i + 5)
      }
      e.goo_release(entries)
      const merged = e.combine(1023, 2)
      assert.deepEqual(list(merged).slice(-4), [1021, 1022, 0, 1])
      e.goo_release(merged)
      e.goo_collect()
      assert.equal(e.goo_live(), base)
      const bytes = e.memory.buffer.byteLength
      assert.throws(() => e.adjacent(2097154), WebAssembly.RuntimeError)
      assert.equal(e.memory.buffer.byteLength, bytes)
      e.goo_reset()
      assert.throws(() => e.combine(1, 2147483647), WebAssembly.RuntimeError)
      assert.equal(e.memory.buffer.byteLength, bytes)
      "#,
    );
  }
}

#[test]
fn user_defined_sources_keep_ranges_compact_and_loop_captures_alive() {
  let module = binary(include_str!("fixtures/iterable.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const base = e.goo_live()
      assert.equal(e.first_after(3, 2), -1)
      const bytes = e.memory.buffer.byteLength
      assert.equal(e.first_after(2147483647, 2), 3)
      assert.equal(e.memory.buffer.byteLength, bytes)
      const p = e.handlers(10000, 4)
      e.goo_collect()
      const rows = Array.from(new Int32Array(e.memory.buffer, p, 10001))
      assert.equal(rows[0], 10000)
      for (let i = 0; i < 10000; i++) {
        assert.equal(e.apply(rows[i + 1], i), i * 2 + 4)
      }
      e.goo_release(p)
      e.goo_collect()
      assert.equal(e.goo_live(), base)
      "#,
    );
  }
}

#[test]
fn declared_patterns_unpack_host_slots_and_trace_escaped_projections() {
  let module = binary(include_str!("fixtures/fn_patterns.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const point = e.goo_alloc(8)
      const delta = e.goo_alloc(8)
      const items = e.goo_alloc(16)
      const text = e.goo_alloc(12)
      words(point, 2).set([3, 5])
      words(delta, 2).set([-1, 2])
      words(items, 4).set([3, 4, 3, 2])
      const bytes = Buffer.from("tea🌿")
      words(text, 1)[0] = bytes.length
      new Uint8Array(e.memory.buffer, text + 4, bytes.length).set(bytes)
      const base = e.goo_live()
      const shifted = e.shift(point, 7, delta, 9)
      assert.deepEqual(Array.from(words(shifted, 2)), [2, 7])
      e.goo_release(shifted)
      const saved = e.save(point, items, text)
      e.goo_collect()
      assert.equal(e.apply(saved, 2), 17)
      e.goo_release(saved)
      e.goo_collect()
      assert.equal(e.goo_live(), base)
      "#,
    );
  }
}

#[test]
fn typed_lambdas_keep_projected_items_alive_until_release() {
  let module = binary(include_str!("fixtures/lambda_results.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const items = e.goo_alloc(16)
      const base = e.goo_live()
      words(items, 4).set([3, 4, -9, 10])
      const reader = e.reader(items, 2)
      words(items, 4).fill(0)
      const steps = e.steps(7, 10000)
      e.goo_collect()
      const results = [-1, 0, 1, 2, 3].map(i => e.read(reader, i, -1))
      assert.deepEqual(results, [-1, 6, -1, 12, -1])
      const callbacks = Array.from(words(steps + 4, 10000))
      for (let i = 0; i < callbacks.length; i++) {
        assert.equal(e.apply(callbacks[i], i), 7 + 2 * i)
        assert.equal(e.apply(callbacks[i], -1), 7)
      }
      e.goo_release(steps)
      e.goo_release(reader)
      e.goo_collect()
      assert.equal(e.goo_live(), base)
      "#,
    );
  }
}

#[test]
fn contextual_callbacks_are_ordinary_host_values_and_keep_their_captures_alive() {
  let module = binary(include_str!("fixtures/using.goo"));
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const base = e.goo_live()
      assert.equal(e.evaluate.length, 2)
      const price = e.price(7)
      const handlers = e.handlers(8, 10000)
      e.goo_collect()
      assert.equal(e.evaluate(6, price), 42)
      const words = Array.from(new Int32Array(e.memory.buffer, handlers, 10001))
      assert.equal(words[0], 10000)
      for (let i = 0; i < 10000; i++) {
        assert.equal(e.evaluate(i, words[i + 1]), 8 + i * 2)
      }
      e.goo_release(price)
      e.goo_release(handlers)
      e.goo_collect()
      assert.equal(e.goo_live(), base)
      "#,
    );
  }
}

#[test]
fn inferred_contextual_results_retain_captured_values_across_collection() {
  check_contextual_handlers(include_str!("fixtures/using_result.goo"));
}

#[test]
fn inferred_lambda_inputs_keep_captured_values_after_collection() {
  check_contextual_handlers(include_str!("fixtures/context_inputs.goo"));
}

#[test]
fn placeholders_preserve_the_types_and_captures_of_stored_callbacks() {
  check_contextual_handlers(include_str!("fixtures/type_holes.goo"));
}

#[test]
fn exhaustive_bindings_retain_values_across_collection() {
  check_contextual_handlers(include_str!("fixtures/exhaustive_bindings.goo"));
}

#[test]
fn default_types_preserve_stored_callbacks_and_their_environments() {
  check_contextual_handlers(include_str!("fixtures/type_defaults.goo"));
}

fn check_contextual_handlers(source: &str) {
  let module = binary(source);
  for engine in ["bun", "node"] {
    host(
      module.clone(),
      engine,
      r#"
      const assert = require("node:assert/strict")
      const code = require("node:fs").readFileSync("program.wasm")
      const e = new WebAssembly.Instance(new WebAssembly.Module(code)).exports
      const words = (p, n) => new Int32Array(e.memory.buffer, p, n)
      const input = e.goo_alloc(16)
      const base = e.goo_live()
      words(input, 4).set([3, 1, -2, 9])
      const steps = e.handlers(input, 7)
      words(input, 4).fill(0)
      e.goo_collect()
      assert.equal(words(steps, 1)[0], 3)
      const result = Array.from(words(steps + 4, 3)).map(f => e.apply(f, 2))
      assert.deepEqual(result, [10, 7, 18])
      e.goo_release(steps)
      e.goo_collect()
      assert.equal(e.goo_live(), base)
      "#,
    );
  }
}
