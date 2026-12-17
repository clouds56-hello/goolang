// The Cargo test supplies its compiler and a new temporary directory.
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { tmpdir } from "node:os";
import { compare_bytes, discover_examples, reproduce } from "../scripts/reproduce";

const [compiler, python, base] = Bun.argv.slice(2);
assert(compiler && python && base, "run with cargo test --test cli -- example_comparison");
const debug = { compiler, examples: join(base, "left side") };
const release = { compiler, examples: join(base, "right side") };

function write(dir: string, file: string, contents: string) {
  const path = join(dir, file);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, contents);
}

const run = () => reproduce(debug, release, [python]);
const temporary = () => readdirSync(tmpdir()).filter(name => name.startsWith("goo-examples-"));
const before = temporary();
const program = 'fn main() { println("pear"); }';
const check = " #[test] fn ok() { assert(true); }";
for (const { examples } of [debug, release]) {
  write(examples, "app.goo", program + check);
  write(examples, "lib/Goo.toml", '[package]\nname = "fruit"');
  write(examples, "lib/src/first.goo", "pub fn price() -> i32 { more::next::n() }");
  write(examples, "lib/src/more/next.goo", "fn n() -> i32 { 7 }");
  write(examples, "lib/src/model/Goo.toml", '[package]\nname = "fruit"');
  write(examples, "lib/src/model/src/label.goo", 'pub const NAME: str = "fig";');
  write(examples, "lib/sample.goo", 'fn main() { println("🍐"); }');
  write(examples, "lib/build/old.goo", "invalid");
  write(examples, "lib/build/fruit.wasm", "previous");
  assert.deepEqual(discover_examples(examples), [
    "app.goo", "lib/Goo.toml", "lib/sample.goo", "lib/src/model/Goo.toml",
  ]);
}
assert.deepEqual(run(), { binaries: 16, apps: 2, libraries: 2, tests: 1, suites: 1, hosts: 3 });
for (const { examples } of [debug, release]) {
  assert.deepEqual(readdirSync(join(examples, "lib/build")).sort(), ["fruit.wasm", "old.goo"]);
  assert.equal(readFileSync(join(examples, "lib/build/fruit.wasm"), "utf8"), "previous");
}
assert.deepEqual(temporary(), before);

const different = (left: number[], right: number[]) =>
  compare_bytes("stdout", Buffer.from(left), Buffer.from(right));
assert.throws(() => different([0, 255], [0, 254]), /stdout differs at byte 1/);
assert.throws(() => different([], [0]), /byte 0/);
assert.throws(() => different([1, 2], [1]), /byte 1/);
write(debug.examples, "app.goo", 'fn main() { println("plum"); }' + check);
assert.throws(run, /app.goo wasm differs at byte/);
write(debug.examples, "app.goo", program + check.replace("ok", "new_case"));
assert.throws(run, /app.goo test list differs at byte/);
write(debug.examples, "app.goo", program + check.replace("true", "false"));
assert.throws(run, /test failures in app/);
write(debug.examples, "app.goo", program + check);
write(release.examples, "app.goo", program + check.replace("true", "false"));
assert.throws(run, /test failures in app/);
write(release.examples, "another.goo", program);
assert.throws(run, /Missing \[another.goo\]/);
assert.deepEqual(temporary(), before);
