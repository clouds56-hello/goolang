import { expect, test } from "bun:test";
import { compiler, decode, run, sourceLimit, type Artifacts } from "../src/compiler.ts";
import { instructions, symbolMarkup, typedTree } from "../src/listing.ts";

const path = new URL("../dist/assets/compiler.wasm", import.meta.url);
const module = await WebAssembly.compile(await Bun.file(path).arrayBuffer());
const compile = compiler(module);

function checked(source: string, minor = 14, target = "cuda"): Artifacts {
  const data = compile(source, minor, target);
  if ("error" in data) throw new Error(data.error);
  return data;
}

test("compiler loads without host imports and reports errors with spans", () => {
  expect(WebAssembly.Module.imports(module)).toEqual([]);
  const result = compile("fn main() { let x: i32 = true; }");
  expect("error" in result && result.error).toContain("expected i32, found bool");
  expect("error" in result && result.error).toContain("main.goo:1:");
  expect(compile("x".repeat(sourceLimit + 1))).toHaveProperty("error");
});

test("MIR and its JSON agree about the branch and loop parameters", async () => {
  const source = await Bun.file(new URL("../examples/ssa.goo", import.meta.url)).text();
  const data = checked(source);
  expect(await run(data)).toBe("25\n");
  expect(await run(checked(source.replace("limit = 9", "limit = 8")))).toBe("20\n");
  const graph = JSON.parse(data.mir_json);
  const { blocks } = graph.functions[graph.entry];
  const main = data.mir[graph.entry];
  expect(main).toMatch(/bb\d+\(%\d+: i32, %\d+: i32\):/);
  expect(blocks.filter((b: { params: number[] }) => b.params.length === 2)).toHaveLength(1);
  expect(data.mir).toEqual(checked(source, 12).mir);
  const marked = symbolMarkup('    %2: str = const "bb2 %1 <img src=x>"');
  expect(marked).toContain('data-symbol="%2" data-definition');
  expect(marked.match(/<button/g)).toHaveLength(1);
  expect(marked).toContain("&lt;img src=x&gt;");
  const names = symbolMarkup("  bb1(%2: bb1):\n    %3: bb1 = copy %2\n    goto bb1(%3)");
  expect(names.match(/data-symbol="bb1"/g)).toHaveLength(2);
});

test("device value links stay within a single tile schedule", () => {
  const first = "  candidate 1 of 2\n    %0: f32 = load x[i, j]\n    store %0 -> y[j]";
  const second = first.replace("candidate 1", "candidate 2");
  const markup = symbolMarkup(first + "\n" + second, "tile");
  expect(markup.match(/data-symbol="1\.%0"/g)).toHaveLength(2);
  expect(markup.match(/data-symbol="2\.%0"/g)).toHaveLength(2);
  expect(markup.match(/data-definition/g)).toHaveLength(2);
  expect(symbolMarkup("  grid bb1 in width", "tile")).not.toContain("data-symbol");
});

test("buffer links include reads, writes and returns in just one candidate", () => {
  const first = [
    "  candidate 1 of 2",
    "  bb1: Buffer<f32, [m, n], Fragment>",
    "  输出: Buffer<dtype, [m, n], Output>",
    "  call tile::gemm(read lhs, read rhs, read/write bb1)",
    "  store bb1[i, j] -> 输出[i, j]",
    "  return 输出",
  ].join("\n");
  const markup = symbolMarkup(first + "\n  candidate 2 of 2\n  call tile::clear(write bb1)", "tile");
  expect(markup.match(/data-symbol="1\.bb1"/g)).toHaveLength(3);
  expect(markup.match(/data-symbol="1\.输出"/g)).toHaveLength(3);
  expect(markup.match(/data-definition/g)).toHaveLength(2);
  expect(markup).not.toContain("Go to block");
  expect(markup).not.toContain('data-symbol="2.');
  expect(markup).toContain("&lt;");
});

test("public Python functions support inspection without a Wasm runtime", () => {
  const data = checked("pub fn add(x, y) { x + y }");
  expect(data.wasm).toBeNull();
  expect(data.ir.functions[0].name).toBe("add");
  expect(data.bytecode[0].body).toContain("BINARY_OP");
  expect(data.pyc).toBeTruthy();
});

test("class bindings expose static methods and imported decorators in IR", async () => {
  const file = new URL("../../examples/torch_layers/src/autograd.goo", import.meta.url);
  const { ir } = checked(await Bun.file(file).text());
  const cls = ir.python_classes!.Square;
  const backward = cls.methods.backward.function;
  expect(ir.functions[backward].name).toBe("Square::backward");
  expect(instructions(ir, backward)).toContain("Python static method on Square · base torch.autograd.Function");
  expect(instructions(ir, backward)).toContain("@torch.autograd.function.once_differentiable");
  expect(instructions(ir, cls.methods.forward.function)).not.toContain("once_differentiable");
  const instance = checked("use python::builtins::object; #[python(class)] pub type C: object { fn f(self) {} }");
  expect(instructions(instance.ir, instance.ir.python_classes!.C.methods.f.function)).toContain("Python instance method on C");
});

test("tile plan chooses the source variant and keeps the full Python module", async () => {
  const file = new URL("../../examples/tile_ops/src/norm.goo", import.meta.url);
  const source = "// Mean square · ε\n" + await Bun.file(file).text();
  const bytes = new TextEncoder().encode(source);
  const base = checked(source);
  for (const [target, expected] of [["cuda", "default"], ["h100", "default"], ["b200", "b200"], ["cann", "cann"]]) {
    const data = checked(source, 14, target);
    const { json, source: span, listing, host } = data.tile_plans!.rms_norm;
    const plan = JSON.parse(json);
    expect(listing).toContain("kernel @rms_norm");
    expect(listing).toContain("target " + target + "  variant " + expected);
    expect(listing).toContain(expected === "cann" ? "tile::reduce_mean(read squares)" : "tile::reduce_sum(read squares)");
    expect(listing.includes("tile::copy(read x[row, ..], write values)")).toBe(expected === "b200");
    expect(listing).not.toContain("undefined");
    const id = data.hir.functions.findIndex(fn => fn.name === "rms_norm");
    const tree = typedTree(data.hir, id, expected);
    expect(tree[0].span).toEqual(span);
    expect(tree.filter(row => row.text.includes("TileVariant"))).toHaveLength(1);
    expect(tree.some(row => row.text.includes("TileIntrinsic tile::parallel"))).toBeTrue();
    expect(tree.some(row => row.text.includes("Let squares: Buffer<f32, [n], Fragment>"))).toBeTrue();
    expect(tree.some(row => row.text.includes("Index: f32  // read weight"))).toBeTrue();
    expect(tree.some(row => row.text.includes("Axes: dtype  // write out"))).toBeTrue();
    expect(host).toBe(data.hir.functions[id].linked_function);
    expect(instructions(data.ir, host!)).toContain("TilePlan @rms_norm");
    expect(data.mir[host!]).toContain("tile.plan @rms_norm");
    expect(data.bytecode[host!].body).toContain("$tile.rms_norm");
    expect(data.ir_json).not.toContain('\\"variants\\"');
    expect(plan.selected).toBe(expected);
    expect(plan.framework).toBe(target === "cann" ? "cann" : "cuda");
    expect(plan.width).toBe(1024);
    expect(data.pyc).toBe(base.pyc);
    expect(data.wasm).toBeNull();
    expect(new TextDecoder().decode(bytes.slice(span!.start, span!.end))).toBe("rms_norm");
    const prefix = new TextDecoder().decode(bytes.slice(0, span!.start)).trimEnd().split("\n");
    if (expected === "default") expect(prefix.at(-2)).toBe("#[kernel(tile)]");
    else expect(prefix.at(-2)).toContain('"' + expected + '"');
  }
  expect(checked("fn main() {}").tile_plans).toBeUndefined();
});

test("kernel inspection associates each set of tile sizes with the correct host", async () => {
  const file = new URL("../../examples/transformer_kernels/src/matrix.goo", import.meta.url);
  const source = await Bun.file(file).text() + `
use python::torch::Tensor;
pub fn tuned(a: Tensor, b: Tensor) -> Tensor { matmul::<_>(a, b) }
pub fn fixed(a: Tensor, b: Tensor) -> Tensor { matmul::<64>(a, b) }
`;
  const data = checked(source);
  const plans = data.tile_plans!;
  expect(plans.matmul.listing).toContain("BM = 32");
  expect(plans.matmul.listing).not.toContain("candidate");
  expect(plans["matmul::<64>"].listing).toContain("BM = 64");
  expect(plans["matmul::<64>"].listing).not.toContain("candidate");
  expect(plans["matmul::<_>"].listing).toContain("candidate 2 of 2");
  const automatic = plans["matmul::<_>"].listing;
  expect(automatic).toContain("acc: Buffer<f32, [32, 64], Fragment>");
  expect(automatic).toContain("acc: Buffer<f32, [64, 64], Fragment>");
  const id = data.hir.functions.findIndex(fn => fn.name === "matmul");
  const tree = typedTree(data.hir, id, "default");
  expect(tree.some(row => row.text.includes("Let acc: Buffer<f32, [BM, BN], Fragment>"))).toBeTrue();
  const product = tree.find(row => row.text.includes("Call tile::gemm: None  // read lhs, read rhs, read/write acc"));
  expect(source.slice(product?.span?.start, product?.span?.end)).toBe("tile::gemm(lhs, rhs, acc)");
  for (const [key, plan] of Object.entries(plans)) {
    expect(instructions(data.ir, plan.host!)).toContain("TilePlan @" + key);
    expect(data.mir[plan.host!]).toContain("tile.plan @" + key);
    expect(data.bytecode[plan.host!].body).toContain("$tile." + key);
  }
});

test("tile limits apply to the selected target before building a plan", async () => {
  const file = new URL("../../examples/transformer_kernels/src/matrix.goo", import.meta.url);
  const source = await Bun.file(file).text();
  const oversized = compile(source.replace("let size = 32;", "let size = 32768;"));
  expect("error" in oversized && oversized.error).toContain("32-bit index range at `y`");
  const small = source.replace(", tune: [(64, 64, 32)]", "").replace("const BM: i32 = 32", "const BM: i32 = 16");
  const cuda = compile(small, 14, "cuda");
  expect("error" in cuda && cuda.error).toContain("row tiles divisible by 32");
  expect(checked(small, 14, "cpu").tile_plans?.matmul.listing).toContain("BM = 16");
});

test("multiple dispatch links possible declarations and lowers to the selected call", async () => {
  const source = await Bun.file(new URL("../examples/dispatch.goo", import.meta.url)).text();
  const data = checked(source);
  const main = data.hir.functions.findIndex(fn => fn.name === "main");
  const tree = typedTree(data.hir, main);
  const call = tree.findIndex(row => row.text.includes("// multiple dispatch"));
  expect(call).toBeGreaterThan(0);
  const targets = tree.slice(call + 1, call + 4);
  expect(targets.map(row => row.text.trim())).toEqual([
    "fn render(n: i32) -> str",
    "fn render(s: str) -> str",
    "fn render(_: None) -> str",
  ]);
  const bytes = new TextEncoder().encode(source);
  for (const { span } of targets) {
    expect(new TextDecoder().decode(bytes.slice(span!.start, span!.end))).toBe("render");
  }
  expect(data.mir[data.hir.functions[main].linked_function!].match(/call @render/g)).toHaveLength(3);
  expect(await run(data)).toBe("21 °C\ncalibrating\noffline\n");
});

test("Python multi calls retain live checks and generic fallback arguments", () => {
  const data = checked(`
    use python::pathlib::Path;
    multi fn label(x: Path) -> str { "file" }
    multi fn label<T>(x: T) -> str { "other" }
    pub fn describe(x) -> str { label(x) }
  `);
  const index = data.hir.functions.findIndex(fn => fn.name === "describe");
  const tree = typedTree(data.hir, index).map(row => row.text).join("\n");
  expect(tree).toContain("multiple dispatch");
  expect(tree).toContain("fn label<T>(x: T) -> str  [T = PyObject]");
  expect(data.mir[data.hir.functions[index].linked_function!]).toContain("matches[");
  expect(data.pyc).toBeTruthy();
});

test("nullable examples run with the same types and return paths shown in HIR", async () => {
  const sample = async (name: string) => {
    const file = new URL(`../examples/${name}.goo`, import.meta.url);
    return checked(await Bun.file(file).text());
  };
  const nullable = await sample("nullable");
  expect(await run(nullable)).toBe("true true true\nHello, guest\nHello, LIN\n");
  const welcome = nullable.hir.functions.findIndex(fn => fn.name === "welcome");
  const access = typedTree(nullable.hir, welcome).filter(row => row.text.includes("SafeAccess ?."));
  expect(access).toHaveLength(2);

  const propagation = await sample("propagation");
  expect(await run(propagation)).toBe(
    'Saved Result::Err(NoneError { message: "n is None" })\n' +
    "Message n is None\nNullable None\nSuccess Result::Ok(42) 42\n",
  );
  const { hir, ir } = propagation;
  const advance = hir.functions.findIndex(fn => fn.name === "advance");
  expect(hir.functions[advance].result).toBe("Result<i32, NoneError>");
  expect(hir.functions.find(fn => fn.name === "maybe_advance")?.result).toBe("i32 | None");
  expect(typedTree(hir, advance).some(row => row.text.includes("Propagate !: i32"))).toBeTrue();
  const body = (name: string) => instructions(ir, ir.functions.findIndex(fn => fn.name === name));
  expect(body("advance")).toContain('Str "n is None"');
  expect(propagation.mir[hir.functions[advance].linked_function!]).toContain(" = err %");
  expect(body("maybe_advance")).not.toContain("n is None");
  const failure = propagation.bytecode.find(fn => fn.name === "advance")!.body;
  expect(failure).toContain("RAISE_VARARGS");
  expect(failure).not.toMatch(/BUILD_TUPLE\s+2\b/);

  const transparent = await sample("transparent");
  expect(await run(transparent)).toBe(
    "Input::Text(\"tea\") tea\nInput::Binary(b'coffee') coffee\nInput::Empty missing\n",
  );
  expect(transparent.hir.functions.find(fn => fn.name === "read")?.params[0].ty).toBe("Input");
});

test("a saved Result keeps intervening work on success and checked failure", async () => {
  const source = await Bun.file(new URL("../examples/saved_result.goo", import.meta.url)).text();
  for (const minor of [12, 13, 14]) {
    const data = checked(source, minor);
    const { bytecode, ir } = data;
    const body = (name: string) => bytecode.find(fn => fn.name === name)!.body;
    expect(body("read")).toContain("RAISE_VARARGS");
    for (const name of ["direct", "mapped", "delayed"]) {
      expect(body(name)).not.toMatch(/BUILD_TUPLE\s+2\b/);
    }
    expect(body("direct")).not.toContain("CHECK_EXC_MATCH");
    expect(body("mapped")).not.toContain("CHECK_EXC_MATCH");
    expect(body("direct")).not.toContain("DELETE_FAST");
    expect(body("mapped")).not.toContain("DELETE_FAST");
    expect(body("delayed")).toMatch(/CHECK_EXC_MATCH[\s\S]*finished reading[\s\S]*RERAISE/);
    expect(instructions(ir, ir.functions.findIndex(fn => fn.name === "delayed"))).toContain("Result slots");
    if (minor === 14) {
      expect(await run(data)).toBe(
        "Result::Ok(3) Result::Ok(3)\nfinished reading\nResult::Ok(3)\n" +
        'finished reading\nResult::Err("missing draft")\n',
      );
    }
  }
});

test("inline capture shows one typed handler for lookup and parsing in every view", async () => {
  const source = await Bun.file(new URL("../examples/exceptions.goo", import.meta.url)).text();
  const data = checked(source);
  expect(await run(data)).toBe("size 16\ncount invalid\nport missing\n");
  const declaration = data.hir.functions.findIndex(fn => fn.name === "read");
  const tree = typedTree(data.hir, declaration);
  const row = tree.find(row => row.text.includes("Catch KeyError | ValueError"));
  expect(row?.text).toContain("Result<int, KeyError | ValueError>");
  expect(source.slice(row?.span?.start, row?.span?.end)).toBe("int(settings[key]).#try(KeyError | ValueError)");
  const index = data.ir.functions.findIndex(fn => fn.name === "read");
  expect(instructions(data.ir, index)).toMatch(/Try \{[\s\S]*Catch v\d+: KeyError \| ValueError \{/);
  expect(data.mir[index]).toMatch(/invoke dict\.index .* unwind (bb\d+)[\s\S]*catch KeyError \| ValueError[\s\S]*invoke to_int .* unwind \1/);
  expect(data.bytecode.find(fn => fn.name === "read")?.body).toContain("CHECK_EXC_MATCH");
});

test("a Goo manager consumes a Result tail and exposes the selected exit in HIR", async () => {
  const source = await Bun.file(new URL("../examples/context_outcomes.goo", import.meta.url)).text();
  const data = checked(source);
  expect(await run(data)).toBe('commit Result::Ok("next")\nskip Result::Ok("next")\nResult::Err("invalid batch size -1")\n');
  const step = data.hir.functions.findIndex(fn => fn.name === "step");
  expect(data.hir.functions[step].result).toBe("Result<str, str>");
  const tree = typedTree(data.hir, step);
  const exit = tree.find(row => row.text.includes("Exit Result<None, i32>"));
  expect(exit?.text).toContain("Result<None, str>");
  expect(exit?.text).toContain("Batch::finish");
  const index = data.ir.functions.findIndex(fn => fn.name === "step");
  expect(data.mir[index]).toMatch(/call @check_size[\s\S]*branch_result[\s\S]*call @Batch::finish/);
  expect(instructions(data.ir, index)).not.toContain("Finally");
});

test("HIR distinguishes additions and retains the original source spans", () => {
  const source = `
    pub fn add(a, b) { a + b }
    pub fn add_integers(a: int, b: int) -> int { a + b }
    pub fn add_i32(a: i32, b: i32) -> i32 { a + b }
  `;
  const { hir } = checked(source);
  for (const [name, result] of [
    ["add", "PyObject  // Python dispatch"],
    ["add_integers", "int  // arbitrary-precision integer"],
    ["add_i32", "i32  // wrapping i32"],
  ]) {
    const rows = typedTree(hir, hir.functions.findIndex(fn => fn.name === name));
    const add = rows.find(row => row.text.includes("Binary Add"))!;
    expect(add.text).toEndWith(result);
    expect(source.slice(add.span!.start, add.span!.end)).toBe("a + b");
  }
});

test("HIR renders the selected declaration, coercions, defaults and inferred requirements", () => {
  const { hir } = checked(`
    fn unused(n: i32 = 2) -> i32 | str { n }
    fn present<Key>(k: Key) -> bool { k in {k: true} }
    fn main() { println(present(4)); }
  `);
  const listing = (name: string) => typedTree(hir, hir.functions.findIndex(fn => fn.name === name))
    .map(row => row.text).join("\n");
  expect(listing("main")).toContain("fn present<Key>(k: Key) -> bool where dict<Key, bool>  [Key = i32]");
  expect(listing("present")).toContain("Inferred dict<Key, bool>");
  expect(listing("unused")).toContain("Removed during linking");
  expect(listing("unused")).toContain("Default n: i32");
  expect(listing("unused")).toContain("Name n: i32 -> i32 | str");
});

test("raw and formatted MIR and IR keep exact float bits, complex components and strings", () => {
  const program = checked('fn main() { println(1.1, 2.2j, "01234567890123456789"); }');
  const listing = instructions(structuredClone(program.ir), 0);
  expect(program.mir_json).toContain('"Float": 4607632778762754458');
  expect(program.mir[0]).toContain("4607632778762754458");
  expect(program.mir[0]).toContain("4612136378390124954");
  expect(program.mir[0]).toContain('"01234567890123456789"');
  expect(program.ir_json).toContain('"Float": 4607632778762754458');
  expect(listing).toContain("Scalar Float 4607632778762754458");
  expect(listing).toContain("Scalar Complex 0, 4612136378390124954");
  expect(listing).toContain('"01234567890123456789"');
});

test("IR uses the selected function's effective generic contract after linking", () => {
  const { ir } = checked(`
    fn dropped<K>(x: K) where set<K> {}
    fn present<Key>(k: Key) -> bool { k in {k: true} }
    fn main() { println(present(4)); }
  `);
  const dropped = ir.type_requirements?.find(c => c.name === "dropped");
  expect(dropped?.declared).toEqual(["set<K>"]);
  expect(dropped?.function).toBeUndefined();
  const index = ir.functions.findIndex(fn => fn.name === "present");
  expect(instructions(ir, index)).toStartWith("fn present<Key>(k: Key) -> bool where dict<Key, bool>");
  expect(instructions(ir, ir.entry!)).toStartWith("fn main() -> NoneType");
});

test("Goo strings and functions survive repeated compilations", async () => {
  for (const minor of [12, 13, 14]) {
    const data = checked('fn main() { println("水", square(8)); } fn square(x: i32) -> i32 { x * x }', minor);
    expect(await run(data)).toBe("水 64\n");
    expect(data.bytecode.map(f => f.name)).toEqual(data.ir.functions.map(f => f.name));
    expect(data.bytecode[0].body).toContain("LOAD_CONST");
    const pyc = new DataView(decode(data.pyc!).buffer);
    expect(pyc.getUint16(0, true)).toBe([3531, 3571, 3627][minor - 12]);
  }
});

test("the runner limits output and offers no filesystem or environment", async () => {
  const spam = checked('fn main() { for i in range(7000) { println("0123456789"); } }');
  await expect(run(spam)).rejects.toThrow("64 KiB");
  const env = checked('use std::env::args; fn main() { println(args()); }');
  await expect(run(env)).rejects.toThrow("host operation");
});
