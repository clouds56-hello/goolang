use super::*;

#[test]
fn file_imports_root_buffers_and_check_untrusted_lengths() {
  let input = binary(
    r#"
    use std::fs::{read_at, read_chunks, IoError};
    pub fn probe(n: i32) -> i32 {
      let path = "data-" + str(n);
      match read_at(path, 4294967311n, 300000) {
        Result::Ok(data) => {
          if data.len() > 0 { assert(data[0] == 17 && data[data.len() - 1] == 42); }
          data.len()
        },
        Result::Err(IoError::PermissionDenied) => -13,
        Result::Err(IoError::Other(number)) => -number,
        Result::Err(_) => -1,
      }
    }
    pub fn prefix(n: i32) -> i32 {
      let sizes = [item.unwrap_or(b"").len() for item in read_chunks("log", 8).take(n)];
      sizes.sum()
    }
  "#,
  );
  let output = binary(
    r#"
    use std::fs::{append_bytes, IoError};
    pub fn save(n: i32) -> bool {
      let data = bytes([0, 255, n]);
      append_bytes("log" + str(n), data) == Result::Err(IoError::PermissionDenied)
    }
  "#,
  );
  let reader = r#"
    const assert = require("node:assert/strict");
    const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"));
    assert.deepEqual(WebAssembly.Module.imports(mod).map(x => x.name), ["read_file"]);
    const instantiate = read_file => new WebAssembly.Instance(mod, {goo: {read_file}}).exports;
    const buf = ptr => {
      const memory = api.memory.buffer;
      return Buffer.from(memory, ptr + 4, new DataView(memory).getUint32(ptr, true));
    };
    const api = instantiate((path, offset, limit, dest, capacity) => {
      api.goo_collect();
      assert.equal(buf(path).toString(), "data-7");
      assert.deepEqual([...buf(offset)], [15, 0, 0, 0, 1]);
      assert.equal(limit, 300000);
      if (dest) {
        assert.equal(capacity, limit);
        const bytes = new Uint8Array(api.memory.buffer, dest, capacity);
        bytes[0] = 17;
        bytes[capacity - 1] = 42;
      } else {
        assert.equal(capacity, 0);
      }
      return limit;
    });
    for (let i = 0; i < 32; i++) {
      assert.equal(api.probe(7), 300000);
      api.goo_collect();
      assert.equal(api.goo_live(), 0);
    }
    assert.equal(instantiate(() => 0).probe(0), 0);
    assert.equal(instantiate(() => -13).probe(0), -13);
    const failed = instantiate((p, o, l, dest) => dest ? -5 : 4);
    assert.equal(failed.probe(0), -5);
    failed.goo_collect();
    assert.equal(failed.goo_live(), 0);
    for (const bad of [() => 300001, () => -2147483648, (p, o, l, dest) => dest ? 1 : 2]) {
      assert.throws(() => instantiate(bad).probe(0), WebAssembly.RuntimeError);
    }
    let calls = 0;
    const chunks = instantiate(() => { calls++; return 8; });
    assert.equal(chunks.prefix(0), 0);
    assert.equal(calls, 0);
    assert.equal(chunks.prefix(1), 8);
    assert.equal(calls, 2);
    const short = instantiate(() => { calls++; return 5; });
    assert.equal(short.prefix(8), 5);
    assert.equal(calls, 4);
    const denied = instantiate(() => { calls++; return -13; });
    assert.equal(denied.prefix(8), 0);
    assert.equal(calls, 5);
  "#;
  let writer = r#"
    const assert = require("node:assert/strict");
    const mod = new WebAssembly.Module(require("node:fs").readFileSync("program.wasm"));
    assert.deepEqual(WebAssembly.Module.imports(mod).map(x => x.name), ["write_file"]);
    function write_file(path, data, append) {
      api.goo_collect();
      const buf = ptr => {
        const memory = api.memory.buffer;
        return Buffer.from(memory, ptr + 4, new DataView(memory).getUint32(ptr, true));
      };
      assert.equal(buf(path).toString(), "log42");
      assert.deepEqual([...buf(data)], [0, 255, 42]);
      assert.equal(append, 1);
      return 13;
    }
    const api = new WebAssembly.Instance(mod, {goo: {write_file}}).exports;
    assert.equal(api.save(42), 1);
    api.goo_collect();
    assert.equal(api.goo_live(), 0);
  "#;
  for runtime in ["node", "bun"] {
    assert_eq!(host(input.clone(), runtime, reader), "");
    assert_eq!(host(output.clone(), runtime, writer), "");
  }
}
