import assert from "node:assert/strict";
import { chromium, type Page } from "playwright-core";
import { preview } from "../preview.ts";
import type { Example } from "../src/examples.ts";

const executablePath = process.env.CHROMIUM_PATH || Bun.which("chromium") || Bun.which("google-chrome");
if (!executablePath) throw new Error("Set CHROMIUM_PATH to a local Chromium executable.");
const server = preview();
const origin = server.url.origin;
const root = origin + "/goolang/";
const issues: string[] = [];

async function testPreview() {
  for (const path of ["/", "/goolang", "/goolang/rfcs/0293?view=full"]) {
    const response = await fetch(origin + path, { redirect: "manual" });
    assert([301, 302].includes(response.status), path);
    const location = new URL(response.headers.get("location")!, origin);
    assert.equal(location.href, root + (path.includes("rfcs") ? "rfcs/0293/?view=full" : ""));
  }
  for (const path of ["missing/", "..%2fpackage.json", "assets/%00", "%2fetc%2fpasswd"]) {
    assert.equal((await fetch(root + path)).status, 404, path);
  }
  const wasm = await fetch(root + "assets/compiler.wasm", { method: "HEAD" });
  assert.equal(wasm.status, 200);
  assert.equal(wasm.headers.get("content-type"), "application/wasm");
}

async function finish(page: Page) {
  await page.locator('#result[aria-busy="false"]').waitFor();
  return await page.locator("#result-text").innerText();
}

async function download(page: Page, filename: string) {
  const wait = page.waitForEvent("download");
  await page.click("#download");
  const file = await wait;
  assert.equal(file.suggestedFilename(), filename);
  const bytes = await Bun.file(await file.path()).bytes();
  await file.delete();
  return bytes;
}

async function testEditor(page: Page) {
  await page.goto(root);
  await page.waitForFunction(() => !!document.getElementById("run")?.onclick);
  const wasmRequests: string[] = [];
  page.on("request", r => { if (r.url().endsWith(".wasm")) wasmRequests.push(r.url()); });
  assert(await page.evaluate(() => !performance.getEntriesByType("resource").some(e => e.name.endsWith(".wasm"))));
  assert.equal((await finish(page)).trim(), "Sum of squares: 55");
  await page.selectOption("#example", "hello");
  await page.selectOption("#example", "squares");
  assert.equal((await finish(page)).trim(), "Sum of squares: 55");
  assert.match(await page.getAttribute("#expand", "href") ?? "", /tab=output/);
  assert.equal(page.workers().length, 0);
  await page.click("#run");
  assert.equal((await finish(page)).trim(), "Sum of squares: 55");
  await page.click("#tab-ir");
  assert.match(await finish(page), /fn main\(\) -> NoneType/);
  await page.selectOption("#function", "1");
  assert.doesNotMatch(await finish(page), /fn main\(\)/);
  await page.locator("#tab-ir").press("ArrowRight");
  assert.match(await finish(page), /RESUME/);
  await page.selectOption("#version", "12");
  assert.match(await finish(page), /RETURN/);
  await page.click("#expand");
  assert.match(page.url(), /playground\/.*tab=bytecode&python=12/);
  await finish(page);
  const pyc = await download(page, "squares.pyc");
  assert.equal(new DataView(pyc.buffer, pyc.byteOffset).getUint16(0, true), 3531);
  await page.click("#tab-ir");
  await page.selectOption("#format", "json");
  const ir = JSON.parse(await finish(page));
  assert.equal(ir.functions[0].name, "main");
  assert.deepEqual(JSON.parse(new TextDecoder().decode(await download(page, "squares.json"))), ir);
  await page.click("#tab-output");
  const program = 'fn main() { println("Goo + 水 <img src=x>"); }';
  await page.fill("#source", program);
  await page.locator("#source").press("Control+Enter");
  assert.equal((await finish(page)).trim(), "Goo + 水 <img src=x>");
  assert.equal(await page.locator(".editor img").count(), 0);
  const module = await download(page, "squares.wasm");
  assert(WebAssembly.validate(module));
  await page.click("#share");
  await page.waitForFunction(() => document.querySelector("#notice")?.textContent === "Playground link copied");
  const address = await page.evaluate(() => navigator.clipboard.readText());
  assert(address.startsWith(root + "playground/"));
  assert(address.includes("#code="));
  await page.goto("about:blank");
  const before = wasmRequests.length;
  await page.goto(address);
  assert.match(await finish(page), /Press Run/);
  assert.equal(await page.inputValue("#source"), program);
  assert.equal(wasmRequests.length, before);
  await page.click("#copy");
  await page.waitForFunction(() => document.querySelector("#notice")?.textContent === "Source copied");
  assert.equal(await page.evaluate(() => navigator.clipboard.readText()), program);

  await page.fill("#source", "fn main() { let x: i32 = true; }");
  await page.click("#run");
  assert.match(await finish(page), /expected i32, found bool/);
  await page.fill("#source", "fn main() {}");
  await page.click("#run");
  assert.match(await finish(page), /without output/);
  await page.fill("#source", "fn main() { println(1.1); }");
  await page.click("#tab-ir");
  assert.match(await finish(page), /4607632778762754458/);
  await page.click("#tab-output");
  await page.fill("#source", "fn main() { loop {} }");
  await page.click("#run");
  await page.locator("#run.stop").waitFor();
  await page.click("#run");
  assert.match(await finish(page), /Stopped/);
  await page.click("#reset");
  assert.equal((await finish(page)).trim(), "Sum of squares: 55");
  assert(!page.url().includes("#code="));

  const examples: Example[] = JSON.parse((await page.textContent("#examples"))!);
  for (const example of examples) {
    await page.selectOption("#example", example.id);
    if (example.id === "ssa") {
      assert.match(await finish(page), /goto bb\d+\(%\d+, %\d+\)/);
      await page.click("#tab-output");
    } else if (example.preview) {
      assert.match(await finish(page), /fn .*\(/, example.file);
      assert.equal(await page.locator("#tab-hir").getAttribute("aria-selected"), "true");
      await page.click(example.python ? "#tab-bytecode" : "#tab-output");
    }
    if (example.local) {
      assert.match(await finish(page), /fn predict/);
      assert.equal(await page.textContent("#python-help pre code"), example.local.command);
    } else if (example.python) {
      if (example.kernel) {
        assert((await finish(page)).startsWith("kernel @" + example.kernel + "("));
        await page.click("#tab-bytecode");
      }
      assert.match(await finish(page), /RESUME/, example.file);
      assert(await page.locator("#python-help").isVisible());
      assert.equal(await page.textContent("#python-help pre code"), example.python.code);
      if (example.python.packages) {
        assert((await page.innerText("#python-help p")).includes(example.python.packages + " installed"));
      }
    } else {
      await page.click("#run");
      assert.equal((await finish(page)).trimEnd(), example.output!.trimEnd(), example.file);
    }
    await page.click("#tab-hir");
    assert.match(await finish(page), /fn .*\(/, example.file);
    await page.click("#tab-mir");
    assert.match(await finish(page), /bb0\(%0: env\)/, example.file);
    await page.click("#tab-ir");
    await page.selectOption("#format", "json");
    const raw = JSON.parse(await finish(page));
    assert(raw.functions.length > 0, example.file);
    if (example.id === "collections") {
      const tally = raw.type_requirements.find((c: { name: string }) => c.name === "tally");
      assert.deepEqual(tally.inferred, ["dict<K, int>"]);
      await page.selectOption("#format", "steps");
      await page.selectOption("#function", String(tally.function));
      assert.match(await finish(page), /fn tally<K>.*where dict<K, int>/);
    }
    await page.click("#tab-bytecode");
    if (example.local) {
      assert.match(await finish(page), /companion libraries/);
      assert(!await page.locator("#download").isVisible());
    } else assert.match(await finish(page), /RESUME/, example.file);
  }
  console.log(`Ran or inspected ${examples.length} examples. Checked errors, stop, reset, clipboard, links and all downloads.`);
}

async function testHir(page: Page) {
  await page.goto(root + "playground/");
  assert.match(await finish(page), /Let numbers: \[i32\]/);
  assert.equal(await page.locator("#tab-hir").getAttribute("aria-selected"), "true");
  assert.equal(await page.locator("#shortcut-action").innerText(), "to compile");
  assert.equal(page.workers().length, 0);
  await page.click("#tab-output");
  assert.equal((await finish(page)).trim(), "Sum of squares: 55");
  assert.equal(await page.locator("#shortcut-action").innerText(), "to run");
  await page.reload();
  assert.equal((await finish(page)).trim(), "Sum of squares: 55");
  await page.click("#tab-hir");
  await page.fill("#source", "fn main() { println(99); }");
  assert.match(await finish(page), /Press Compile/);
  assert.equal(await page.locator(".hir-source").count(), 0);
  assert(await page.locator("#download").isHidden());
  await page.click("#run");
  assert.match(await finish(page), /Literal 99: i32/);
  await page.click("#reset");
  assert.match(await finish(page), /Let numbers: \[i32\]/);
  await page.selectOption("#example", "hello");
  assert.match(await finish(page), /fn main\(/);
  assert.equal(await page.locator("#tab-hir").getAttribute("aria-selected"), "true");
  await page.goto(root + "playground/?example=call_selection");
  const cart = await finish(page);
  assert.match(cart, /fn Cart::sum\(self\) -> i32/);
  assert.match(cart, /fn sum\(cart: Cart\) -> i32/);
  assert.match(cart, /Call std::iter::sum: i32/);
  assert.match(cart, /Selector \.std::iter::sum/);
  assert.equal(page.workers().length, 0);
  await page.locator(".hir-source").filter({ hasText: "Selector .::sum" }).click();
  const selector = await page.locator("#source").evaluate((el: HTMLTextAreaElement) =>
    el.value.slice(el.selectionStart, el.selectionEnd));
  assert.equal(selector, "cart.::sum");
  await page.click("#tab-output");
  await page.click("#run");
  assert.equal((await finish(page)).trim(), "8 11 10\n8 11 10");
  await page.goto(root + "playground/?example=dispatch");
  assert.match(await finish(page), /multiple dispatch/);
  assert.equal(page.workers().length, 0);
  const choices = page.locator(".hir-source").filter({ hasText: "fn render(" });
  assert.equal(await choices.count(), 3);
  await choices.filter({ hasText: "(_: None)" }).click();
  const target = await page.locator("#source").evaluate((el: HTMLTextAreaElement) =>
    el.value.slice(el.selectionStart, el.selectionEnd + 9));
  assert.equal(target, "render(_: None)");
  await page.click("#tab-mir");
  const render = await finish(page);
  assert.equal(render.match(/call @render/g)?.length, 3, render);
  await page.goto(root + "playground/?example=add");
  assert.match(await finish(page), /Binary Add: PyObject +\/\/ Python dispatch/);
  assert.equal(page.workers().length, 0);
  await page.selectOption("#function", { label: "add_integers" });
  assert.match(await finish(page), /Binary Add: int +\/\/ arbitrary-precision integer/);
  await page.selectOption("#function", { label: "add_i32" });
  assert.match(await finish(page), /Binary Add: i32 +\/\/ wrapping i32/);
  await page.selectOption("#format", "json");
  const hir = JSON.parse(await finish(page));
  assert.equal(hir.functions.length, 3);
  assert.deepEqual(JSON.parse(new TextDecoder().decode(await download(page, "add.hir.json"))), hir);
  assert.equal(page.workers().length, 0);
  await page.click("#tab-ir");
  assert.match(await finish(page), /fn add_i32\(/);
  await page.click("#tab-bytecode");
  assert.match(await finish(page), /LOAD_GLOBAL +\d+ +\$add_i32/);
  await page.click("#tab-hir");
  assert.equal(await page.inputValue("#format"), "json");
  await page.selectOption("#format", "steps");
  assert.match(await finish(page), /fn add_i32\(/);
  // A dropped declaration changes the indices of the live declarations.
  // The generated closure only exists on the linked side.
  const source = `fn main() { println("水 🌏 <img src=x>"); }
fn dropped(a: i32, b: i32) -> i32 { a + b }
pub fn offset(n: i32) -> (i32) => i32 { x => x + n }`;
  await page.fill("#source", source);
  await page.click("#run");
  assert.match(await finish(page), /fn main\(/);
  assert.equal(await page.locator(".editor img").count(), 0);
  await page.selectOption("#function", { label: "dropped" });
  assert.match(await finish(page), /Removed during linking/);
  await page.locator(".hir-source").filter({ hasText: "Binary Add" }).click();
  const selection = await page.locator("#source").evaluate((el: HTMLTextAreaElement) =>
    el.value.slice(el.selectionStart, el.selectionEnd));
  assert.equal(selection, "a + b");
  await page.click("#tab-mir");
  assert.match(await finish(page), /removed during linking/);
  await page.click("#tab-ir");
  assert.match(await finish(page), /removed during linking/);
  await page.selectOption("#function", { label: "main" });
  await page.click("#tab-hir");
  assert.match(await finish(page), /fn main\(/);
  await page.selectOption("#function", { label: "offset" });
  await page.click("#tab-ir");
  assert.match(await finish(page), /fn offset\(/);
  const helper = page.locator("#function option").filter({ hasText: "$lambda" });
  await page.selectOption("#function", { label: await helper.innerText() });
  await page.click("#tab-hir");
  assert.match(await finish(page), /generated during lowering/);
  await page.click("#tab-bytecode");
  assert.match(await finish(page), /\$add_i32/);
  await page.fill("#source", `multi fn choose(n: i32) -> i32 { n + 1 }
multi fn choose(n: str) -> str { n + "!" }
fn main() { println(choose(1), choose("go")); }`);
  await page.click("#tab-hir");
  assert.match(await finish(page), /fn main\(/);
  await page.selectOption("#function", { label: "fn choose(n: str) -> str" });
  assert.match(await finish(page), /Binary Add: str +\/\/ concatenation/);
  await page.click("#tab-bytecode");
  assert.doesNotMatch(await finish(page), /\$add_i32/);
  await page.click("#tab-hir");
  await page.selectOption("#function", { label: "fn choose(n: i32) -> i32" });
  await page.click("#tab-bytecode");
  assert.match(await finish(page), /\$add_i32/);
  await page.goto(root + "playground/?example=add&tab=bytecode");
  assert.match(await finish(page), /RESUME/);
  await page.goto(root + "playground/?example=add&tab=hir#code=" + encodeURIComponent("pub fn shared(x: i32) -> i32 { x }"));
  assert.match(await finish(page), /Press Compile/);
  assert.equal(page.workers().length, 0);
  await page.click("#run");
  assert.match(await finish(page), /fn shared\(/);
  console.log("Checked HIR source selection, downloads, dispatch and linked functions.");
}

async function testMir(page: Page) {
  await page.goto(root + "playground/?example=ssa");
  const listing = await finish(page);
  const loop = listing.match(/(bb\d+)\((%\d+): i32, %\d+: i32\):/)!;
  assert.equal(await page.locator("#tab-mir").getAttribute("aria-selected"), "true");
  for (const symbol of loop.slice(1)) {
    const tokens = page.locator('[data-symbol="' + symbol + '"]');
    await tokens.last().click();
    assert.equal(await page.locator("[data-symbol][data-definition]:focus").textContent(), symbol);
    assert.equal(await page.locator("[data-symbol].marked").count(), await tokens.count());
  }
  await page.selectOption("#format", "json");
  const json = await finish(page);
  assert.equal(new TextDecoder().decode(await download(page, "ssa.mir.json")), json + "\n");
  const graph = JSON.parse(json);
  assert.equal(graph.functions[graph.entry].name, "main");
  await page.locator("#tab-mir").press("ArrowLeft");
  assert.match(await finish(page), /fn main\(/);
  await page.locator("#tab-hir").press("ArrowRight");
  assert.equal(await finish(page), json);
  await page.selectOption("#format", "steps");
  assert.equal(await finish(page), listing);

  await page.goto(root + "playground/?example=exceptions&tab=mir");
  await finish(page);
  await page.selectOption("#function", { label: "read" });
  assert.match(await finish(page), /invoke dict\.index[\s\S]*catch KeyError \| ValueError/);
  await page.click("#tab-ir");
  assert.match(await finish(page), /Catch v\d+: KeyError \| ValueError/);
  await page.click("#tab-output");
  assert.match(await finish(page), /size 16\ncount invalid\nport missing/);

  await page.goto(root + "playground/?example=saved_result&tab=mir");
  await finish(page);
  await page.selectOption("#function", { label: "delayed" });
  assert.match(await finish(page), /call @read[\s\S]*finished reading[\s\S]*branch_result[\s\S]*propagate_err/);
  await page.click("#tab-bytecode");
  assert.match(await finish(page), /RERAISE/);
  await page.click("#tab-mir");
  assert.match(await finish(page), /fn delayed/);
  await page.fill("#source", `fn even(n: i32) -> bool { n == 0 || odd(n - 1) }
fn odd(n: i32) -> bool { n != 0 && even(n - 1) }
fn main() { println(even(4)); }`);
  await page.click("#tab-ir");
  await finish(page);
  const worker = await page.locator("#function option").filter({ hasText: "$tail_group" }).innerText();
  await page.selectOption("#function", { label: worker });
  await page.click("#tab-mir");
  assert.match(await finish(page), /generated after MIR/);
  await page.click("#tab-ir");
  assert((await finish(page)).includes(worker));
  await page.goto(root + "playground/?example=ssa&tab=mir#code=" + encodeURIComponent('fn main() { println("<img> bb2 %4"); }'));
  assert.match(await finish(page), /Press Compile/);
  assert.equal(page.workers().length, 0);
  await page.click("#run");
  assert.match(await finish(page), /"<img> bb2 %4"/);
  assert.equal(await page.locator('#result-text img, [data-symbol="bb2"]').count(), 0);
  console.log("Checked MIR definitions, control flow, JSON, tail workers and propagation.");
}

async function testKernels(page: Page) {
  await page.goto(root + "playground/?example=rms_norm");
  assert.match(await finish(page), /kernel @rms_norm[\s\S]*threads 128[\s\S]*tile::reduce_sum\(read squares\)/);
  assert(await page.locator("#tab-output").isHidden());
  await page.selectOption("#target", "b200");
  const listing = await finish(page);
  assert.match(listing, /threads 256[\s\S]*tile::copy\(read x\[row, \.\.\], write values\)/);
  await page.locator('[data-symbol="%3"]').last().click();
  assert.equal(await page.locator("[data-symbol][data-definition]:focus").textContent(), "%3");
  assert.equal(await page.locator("[data-symbol].marked").count(), 2);
  assert.match(await page.innerText("#schedule"), /B200 override · 256 threads/);
  assert(await page.locator("#source").evaluate(el => el.scrollTop > 0));
  const override = JSON.parse(new TextDecoder().decode(await download(page, "rms_norm.plan.json")));
  assert.equal(override.implementation.threads, 256);
  assert.equal(override.selected, "b200");
  assert(page.url().includes("target=b200"));
  await page.click("#tile-switch");
  assert.deepEqual(JSON.parse(await finish(page)), override);
  await page.reload();
  assert.deepEqual(JSON.parse(await finish(page)), override);
  await page.click("#tile-switch");
  assert.equal(await finish(page), listing);
  await page.click("#tab-hir");
  const tree = await finish(page);
  assert.match(tree, /TileVariant b200[\s\S]*TileIntrinsic tile::copy/);
  assert.doesNotMatch(tree, /TileVariant default|tile_launch/);
  await page.locator("#result-text .hir-source").filter({ hasText: "TileIntrinsic tile::copy" }).first().click();
  assert.equal(await page.locator("#source").evaluate((e: HTMLTextAreaElement) =>
    e.value.slice(e.selectionStart, e.selectionEnd)), "tile::copy");
  await page.click("#tab-mir");
  assert.match(await finish(page), /tile\.plan @rms_norm[\s\S]*call @std::tile_launch/);
  await page.click("#tab-ir");
  const host = await finish(page);
  assert.match(host, /TilePlan @rms_norm[\s\S]*Call @std::tile_launch/);
  assert.doesNotMatch(host, /variants|Str "|PythonClass/);
  assert.match(await page.innerText("#schedule"), /Generated host launcher/);
  await page.click("#tab-bytecode");
  assert.match(await finish(page), /LOAD_GLOBAL.*\$tile\.rms_norm/);
  await page.selectOption("#version", "13");
  assert.match(await finish(page), /LOAD_GLOBAL.*\$tile\.rms_norm/);
  assert(page.url().includes("target=b200"));
  assert(page.url().includes("python=13"));
  await page.reload();
  assert.match(await finish(page), /LOAD_GLOBAL.*\$tile\.rms_norm/);
  await page.click("#tile-switch");
  assert.equal(await finish(page), listing);
  await page.selectOption("#target", "cann");
  assert.match(await finish(page), /variant cann[\s\S]*tile::reduce_mean\(read squares\)/);
  assert.doesNotMatch(await page.innerText("#schedule"), /threads|undefined/);
  await page.locator("#tab-plan").press("ArrowRight");
  assert.match(await finish(page), /fn rms_norm[\s\S]*TileVariant cann/);
  await page.locator("#tab-hir").press("Home");
  assert.match(await finish(page), /variant cann/);
  await page.selectOption("#example", "tile_matmul");
  assert.match(await finish(page), /const BM = 32[\s\S]*pipelined p[\s\S]*tile::gemm\(read lhs, read rhs, read\/write acc\)/);
  assert.equal(await page.inputValue("#target"), "cuda");
  assert(await page.locator("#source").evaluate(el => el.scrollTop > 0));
  await page.locator('[data-symbol="acc"]').last().click();
  assert.equal(await page.locator("[data-symbol][data-definition]:focus").textContent(), "acc");
  assert.equal(await page.locator("[data-symbol].marked").count(), 4);
  await page.click("#tab-hir");
  const matrix = await finish(page);
  assert.match(matrix, /Let acc: Buffer<f32, \[BM, BN\], Fragment>/);
  await page.locator("#result-text .hir-source").filter({ hasText: "read/write acc" }).click();
  assert.equal(await page.locator("#source").evaluate((e: HTMLTextAreaElement) =>
    e.value.slice(e.selectionStart, e.selectionEnd)), "tile::gemm(lhs, rhs, acc)");
  await page.click("#tab-plan");
  await finish(page);
  await page.selectOption("#kernel", "add");
  assert.match(await finish(page), /kernel @add/);
  assert.equal(await page.locator("#source").evaluate(el => el.scrollTop), 0);
  assert(page.url().includes("kernel=add"));
  await page.click("#tab-ir");
  await page.selectOption("#function", { label: "matmul" });
  assert.match(await finish(page), /TilePlan @matmul/);
  await page.selectOption("#function", { label: "add" });
  await page.reload();
  assert.match(await finish(page), /TilePlan @add/);
  await page.click("#tile-switch");
  assert.match(await finish(page), /kernel @add/);
  const edited = (await page.inputValue("#source")).replace("let size = 32", "let size = 16");
  await page.fill("#source", edited);
  await page.click("#share");
  await page.waitForFunction(() => document.querySelector("#notice")?.textContent === "Playground link copied");
  await page.goto(await page.evaluate(() => navigator.clipboard.readText()));
  await page.reload();
  assert.match(await finish(page), /Press Compile/);
  assert.equal(page.workers().length, 0);
  await page.click("#run");
  assert.match(await finish(page), /kernel @add[\s\S]*ceildiv\(n, 16\)/);
  const wrapper = "\nuse python::torch::Tensor;\npub fn tuned(a: Tensor, b: Tensor) -> Tensor { matmul::<_>(a, b) }\n";
  await page.fill("#source", edited + wrapper);
  await page.click("#run");
  await finish(page);
  await page.selectOption("#kernel", "matmul::<_>");
  assert.match(await finish(page), /candidate 1 of 2[\s\S]*candidate 2 of 2/);
  await page.locator('[data-symbol="2.acc"]').last().click();
  assert.equal(await page.locator('[data-symbol="2.acc"].marked').count(), 4);
  assert.equal(await page.locator('[data-symbol="1.acc"].marked').count(), 0);
  const automatic = JSON.parse(new TextDecoder().decode(await download(page, "matmul_auto.plan.json")));
  assert.equal(automatic.implementation.candidates[0].constants.BM, 64);
  await page.click("#tab-ir");
  assert.match(await finish(page), /TilePlan @matmul::<_>/);
  await page.click("#tab-hir");
  assert.match(await finish(page), /TileConst BM = 32/);
  await page.click("#tab-mir");
  assert.match(await finish(page), /tile\.plan @matmul::<_>/);
  await page.click("#tab-plan");
  await page.fill("#source", edited.replace("tile::clear(acc);", ""));
  await page.click("#run");
  assert.match(await finish(page), /fill .acc. before reading it[\s\S]*tile::clear\(acc\)/);
  await page.fill("#source", edited.replace("tile::gemm", "tile::missing"));
  await page.click("#run");
  assert.match(await finish(page), /missing|unsupported/);
  assert(await page.locator("#schedule").isHidden());
  assert(await page.locator("#download").isHidden());
  await page.click("#reset");
  assert.match(await finish(page), /kernel @matmul/);
  assert.equal(await page.locator("#kernel option").count(), 2);
  await page.goto(root + "playground/?example=mixed_pipeline");
  assert.match(await finish(page), /fn predict/);
  await page.selectOption("#function", { label: "classify" });
  assert.match(await finish(page), /#\[target\(wasm\)\]/);
  await page.selectOption("#function", { label: "tokenize" });
  assert.match(await finish(page), /#\[target\(native\)\]/);
  await page.click("#tab-plan");
  assert.match(await finish(page), /kernel @probabilities/);

  // A plan can be edited into an ordinary program and back again.
  const pipeline = await page.inputValue("#source");
  await page.fill("#source", 'fn main() { println("edited"); }');
  await page.click("#run");
  assert.match(await finish(page), /Press Run/);
  assert(await page.locator("#tab-plan").isHidden());
  await page.click("#run");
  assert.equal((await finish(page)).trim(), "edited");
  await page.selectOption("#example", "hello");
  await page.fill("#source", pipeline);
  await page.click("#run");
  assert.match(await finish(page), /kernel @probabilities/);
  assert(await page.locator("#tab-output").isHidden());
  console.log("Checked tile plans, source locations, downloads, edited links and mixed targets.");
}

async function testLibrary(page: Page) {
  await page.goto(root + "rfcs/");
  const rows = page.locator("#proposals .proposal");
  assert.equal(await rows.count(), 24);
  const newest = await rows.first().innerText();
  await page.locator("#pagination").getByText("Next").click();
  assert(page.url().includes("page=2"));
  assert.notEqual(await rows.first().innerText(), newest);
  await page.goBack();
  assert.equal(await rows.first().innerText(), newest);
  await page.selectOption("#order", "oldest");
  assert.match(await rows.first().innerText(), /0001/);
  await page.selectOption("#status", "Deferred");
  assert.match(await rows.first().innerText(), /0254/);
  await page.fill("#query", "nonsense000");
  assert(await page.locator("#none").isVisible());
  await page.click("#none button");
  await page.fill("#query", "RFC 1");
  assert.equal(await rows.count(), 1);
  assert.match(await rows.first().innerText(), /0001/);
  await page.fill("#query", "RFC 0293");
  assert.equal(await rows.count(), 1);
  await page.reload();
  assert.equal(await rows.count(), 1);
  await rows.first().click();
  assert.match(page.url(), /rfcs\/0293\/$/);
  await page.locator(".contents").getByText("Guide", { exact: true }).click();
  assert(page.url().endsWith("#guide"));
  await page.locator(".code-block [data-copy]").first().click();
  await page.waitForFunction(() => document.querySelector("#notice")?.textContent === "Copied");
  assert.match(await page.evaluate(() => navigator.clipboard.readText()), /Sequence<T>/);
  await page.locator("a.try").first().click();
  assert.match(await finish(page), /Press Run/);
  assert.match(await page.inputValue("#source"), /Sequence<T>/);
  await page.click("#run");
  assert.equal((await finish(page)).trim(), "9\no");
  await page.click("#guide");
  assert(page.url().endsWith("rfcs/0293/#program-1"));
  assert(await page.locator("#program-1").isVisible());
  await page.goto(root + "rfcs/0001/");
  assert(await page.locator('.revisions a[href$="rfcs/0082/"]').count());
  await page.click('nav#navigation a[href$="examples/"]');
  await page.getByRole("button", { name: "Python", exact: true }).click();
  await page.fill("#query", "PyTorch");
  const visible = page.locator("#gallery article:visible");
  assert.equal(await visible.count(), 3);
  await page.getByRole("link", { name: "Write a custom backward pass" }).click();
  assert.match(await finish(page), /RESUME/);
  assert.equal(await page.textContent("#function option:checked"), "Square::backward");
  await page.click("#guide");
  assert(page.url().endsWith("docs/python/#write-a-custom-backward-pass"));
  await page.goto(root + "examples/?group=Python&q=PyTorch");
  await page.getByRole("link", { name: "Train a PyTorch layer" }).click();
  assert.match(await finish(page), /RESUME/);
  assert.equal(await page.textContent("#function option:checked"), "Projection::forward");
  await page.click("#guide");
  assert(page.url().endsWith("docs/python/#define-a-python-subclass"));
  await page.goto(root + "examples/?group=Python&q=PyTorch");
  await page.getByRole("link", { name: "PyTorch models" }).click();
  assert.match(await finish(page), /RESUME/);
  await page.click("#guide");
  assert(page.url().endsWith("docs/python/#call-a-model-through-an-interface"));
  await page.goto(root + "examples/?group=Packages");
  assert.equal(await visible.count(), 4);
  await page.getByRole("link", { name: "Standalone model search" }).click();
  assert(page.url().endsWith("docs/standalone/#run-goo-first"));
  await page.goto(root + "docs/");
  await page.getByRole("link", { name: "Example projects", exact: true }).click();
  await page.getByRole("link", { name: /^Transformer kernels/ }).click();
  assert(page.url().endsWith("docs/transformer_kernels/"));
  await page.locator(".related-examples").getByText("FlashAttention", { exact: true }).click();
  const forward = await finish(page);
  assert.match(forward, /kernel @flash_fwd[\s\S]*bq in reverse\(ceildiv\(m, 32\)\)/);
  assert.match(forward, /store out in order \[batch, m, heads, dim\]/);
  assert.match(forward, /tile::group\(h, kv_heads\)/);
  await page.goto(root + "docs/transformer_kernels/");
  await page.locator(".related-examples").getByText("FlashAttention backward", { exact: true }).click();
  assert.match(await finish(page), /kernel @flash_dq[\s\S]*tile::reduce_sum[\s\S]*return dq, delta/);
  await page.selectOption("#kernel", "flash_dq::<64, 64, 128, 2>");
  assert.match(await finish(page), /const BM = 64, BN = 64, THREADS = 128, STAGES = 2/);
  await page.selectOption("#kernel", "flash_dkv");
  assert.match(await finish(page), /kernel @flash_dkv[\s\S]*return dk, dv/);
  await page.goto(root + "docs/rotary_lm/");
  await page.locator(".related-examples").getByText("Llama training step", { exact: true }).click();
  assert.match(await finish(page), /backward/);
  await page.click("#guide");
  assert(page.url().endsWith("docs/rotary_lm/#train-with-goo-kernels"));
  await page.goto(root + "docs/tilelang/");
  await page.locator('a.try[href*="tab=plan"]').first().click();
  assert.match(await finish(page), /Press Compile/);
  assert.equal(page.workers().length, 0);
  await page.click("#run");
  assert.match(await finish(page), /kernel @rms_norm/);
  await page.click("#guide");
  assert(page.url().includes("docs/tilelang/#program-"));
  console.log("Checked search, pagination and filters, RFC history, contents, example navigation and guide links.");
}

async function testLayout(page: Page) {
  for (const width of [320, 390, 768, 880, 1280, 1440]) {
    await page.setViewportSize({ width, height: 900 });
    for (const route of ["", "playground/", "playground/?example=ssa", "playground/?example=tensors", "playground/?example=add&tab=hir",
      "playground/?example=rms_norm&target=b200", "playground/?example=tile_matmul&tab=ir",
      "playground/?example=flash_attention&tab=hir", "playground/?example=flash_backward", "playground/?example=mixed_pipeline",
      "playground/?example=torch_layers", "playground/?example=torch_autograd", "rfcs/0320/", "examples/", "examples/?group=Packages", "docs/tilelang/",
      "docs/transformer_kernels/", "docs/rotary_lm/", "docs/torch_layers/", "docs/standalone/", "rfcs/0319/", "rfcs/0318/", "rfcs/", "rfcs/0293/", "docs/", "docs/python/", "start/"]) {
      await page.goto(root + route);
      await page.evaluate(() => document.fonts.ready);
      if (route.startsWith("playground")) await finish(page);
      const problems = await page.evaluate(() => {
        const issues: string[] = [];
        if (document.documentElement.scrollWidth > innerWidth) issues.push("horizontal scroll");
        const command = document.querySelector<HTMLElement>("#python-help.shell pre");
        if (command && command.scrollWidth > command.clientWidth) issues.push("clipped shell command");
        const tree = document.querySelector<HTMLElement>('#result[data-tab="hir"]');
        if (tree && tree.scrollWidth > tree.clientWidth + 1) issues.push("clipped HIR row");
        const kernel = document.querySelector<HTMLElement>("#result:has(.kernel-ir)");
        if (kernel && kernel.scrollWidth > kernel.clientWidth + 1) issues.push("clipped kernel operation");
        for (const item of document.querySelectorAll<HTMLElement>(".toolbar,.result-head,#inspector,#schedule,.editing")) {
          if (item.scrollWidth > item.clientWidth + 1) issues.push(item.className || item.id);
        }
        for (const item of document.querySelectorAll<HTMLElement>(".code-block pre,.table-wrap")) {
          if (item.scrollWidth > item.clientWidth && item.tabIndex < 0) issues.push("inaccessible horizontal scroll");
        }
        const link = document.querySelector(".prose p a, .intro p a");
        if (link && !getComputedStyle(link).textDecorationLine.includes("underline")) issues.push("link color only");
        return issues;
      });
      assert.deepEqual(problems, [], width + "px " + route + " " + problems.join(", "));
    }
  }
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(root);
  await page.click("#theme");
  await page.reload();
  assert.equal(await page.locator("html").getAttribute("data-theme"), "dark");
  await page.click("#menu");
  assert(await page.locator("#navigation").isVisible());
  await page.keyboard.press("Escape");
  assert(!await page.locator("#navigation").isVisible());
  await page.click("#menu");
  await page.getByRole("link", { name: "Features" }).click();
  assert(page.url().endsWith("#features"));
  assert(!await page.locator("#navigation").isVisible());
  console.log("Checked page layouts at six viewport widths, mobile navigation and theme persistence.");
}

try {
  await testPreview();
  const browser = await chromium.launch({ executablePath, args: ["--disable-background-networking"] });
  try {
    const page = await browser.newPage({ colorScheme: "light", viewport: { width: 1280, height: 900 } });
    page.setDefaultTimeout(10000);
    await page.context().grantPermissions(["clipboard-read", "clipboard-write"], { origin });
    page.on("pageerror", e => issues.push(e.message));
    page.on("response", r => {
      if (r.status() >= 400 || !r.url().startsWith(root)) issues.push(`${r.status()} ${r.url()}`);
    });
    await testEditor(page);
    await testHir(page);
    await testMir(page);
    await testKernels(page);
    await testLibrary(page);
    await testLayout(page);
    assert.deepEqual(issues, []);
  } finally {
    await browser.close();
  }
} finally {
  server.stop(true);
}
