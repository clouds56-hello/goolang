import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { resolve } from "node:path";
import { compiler, decode } from "../src/compiler.ts";
import type { Example } from "../src/examples.ts";

const dist = resolve(import.meta.dir, "../dist");
const binary = process.env.GOO_BIN || resolve(import.meta.dir, "../../target/debug/goo");
const compile = compiler(await WebAssembly.compile(await Bun.file(resolve(dist, "assets/compiler.wasm")).arrayBuffer()));
const html = await Bun.file(resolve(dist, "playground/index.html")).text();
const programs: Example[] = JSON.parse(html.match(/<script id="examples" type="application\/json">(.*?)<\/script>/)![1]);
const dir = mkdtempSync(resolve(tmpdir(), "goo-site-"));

function cli(args: string[]) {
  const result = Bun.spawnSync([binary, ...args], { cwd: dir });
  if (!result.success) throw new Error(result.stderr.toString());
  return result.stdout.toString().trimEnd();
}

async function compare(data: string, name: string) {
  const bytes = await Bun.file(resolve(dir, name)).bytes();
  assert.equal(Buffer.compare(bytes, decode(data)), 0, "Artifact mismatch for " + name);
}

try {
  let modules = 0;
  let bytecode = 0;
  let plans = 0;
  for (const { file, id, source, python, preview, local, kernel } of programs) {
    await Bun.write(resolve(dir, file), source);
    const ir = cli(["ir", file]);
    const mir = cli(["mir", file]);
    const graph = cli(["mir", "--json", file]);
    const hir = JSON.parse(cli(["hir", file]));
    assert.equal(hir.files[0], file);
    hir.files[0] = "main.goo";
    if (preview) {
      assert.deepEqual(preview.hir, hir, "Initial HIR mismatch for " + file);
      assert.equal(hir.functions[preview.declaration].linked_function, JSON.parse(ir).entry ?? 0);
    }
    for (const minor of [12, 13, 14]) {
      const data = compile(source, minor);
      if ("error" in data) throw new Error(data.error);
      assert.deepEqual(data.hir, hir, "HIR mismatch for " + file);
      assert.equal(data.mir.join("\n\n"), mir, "MIR mismatch for " + file);
      assert.equal(data.mir_json, graph, "MIR graph mismatch for " + file);
      assert.equal(data.ir_json, ir, "IR mismatch for " + file);
      if (kernel && minor === 14) {
        assert(data.tile_plans?.[kernel], "Missing plan for " + kernel);
        for (const [name, plan] of Object.entries(data.tile_plans)) {
          assert.equal(plan.json, cli(["tile", file, "--kernel", name]), "Plan mismatch for " + name);
          assert.equal(plan.listing, cli(["tile", file, "--kernel", name, "--emit", "schedule"]), "Schedule mismatch for " + name);
          plans++;
        }
        if (id === "rms_norm") {
          for (const target of ["b200", "h100", "cann", "cpu"]) {
            const selected = compile(source, minor, target);
            if ("error" in selected) throw new Error(selected.error);
            const flag = target === "cann" || target === "cpu" ? "--framework" : "--device";
            assert.equal(selected.tile_plans?.[kernel].json, cli(["tile", file, "--kernel", kernel, flag, target]));
            assert.equal(selected.tile_plans?.[kernel].listing,
              cli(["tile", file, "--kernel", kernel, flag, target, "--emit", "schedule"]));
            assert.equal(selected.pyc, data.pyc, "A tile preview changed the module");
            plans++;
          }
        }
      }
      if (local) {
        assert.equal(data.pyc, null);
        assert.match(data.python_error!, /native target/);
        continue;
      }
      const pyc = `${id}_${minor}.pyc`;
      cli(["build", file, "-t", "python", "--python-version", "3." + minor, "-o", pyc]);
      await compare(data.pyc!, pyc);
      await Bun.write(resolve(dir, `${id}_${minor}.json`), JSON.stringify(data.bytecode));
      bytecode++;
      if (minor === 14 && !python) {
        const wasm = id + ".wasm";
        cli(["build", file, "-t", "wasm", "-o", wasm]);
        await compare(data.wasm!, wasm);
        modules++;
      }
    }
  }
  console.log(`CLI matches the browser compiler for ${programs.length} HIR, MIR and IR listings, ${plans} tile plans, ${modules} Wasm modules and ${bytecode} .pyc files.`);
  for (const interpreter of Bun.argv.slice(2)) {
    const test = resolve(import.meta.dir, "../../tests/site_bytecode.py");
    const result = Bun.spawnSync([interpreter, "-I", test], { cwd: dir, stdout: "inherit", stderr: "inherit" });
    assert(result.success, "Bytecode check failed for " + interpreter);
  }
} finally {
  rmSync(dir, { recursive: true });
}
