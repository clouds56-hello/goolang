import { existsSync, mkdirSync, rmSync } from "node:fs";
import { resolve } from "node:path";
import { landscape, logo } from "./art.ts";
import { compiler, run } from "./src/compiler.ts";
import { examples as definitions, type Example } from "./src/examples.ts";
import { page } from "./src/layout.ts";
import { article, documents, listGuides, listProposals, processDoc, proposals } from "./src/library.ts";
import { entryDeclaration } from "./src/listing.ts";
import { gallery, home, playground, start } from "./src/screens.ts";

const site = import.meta.dir;
const repo = resolve(site, "..");
const dist = resolve(site, "dist");
const assets = resolve(dist, "assets");
const target = "wasm32-unknown-unknown";
const profile = "pages";
const targetDir = resolve(repo, process.env.CARGO_TARGET_DIR || "target");
const wasm = Bun.file(resolve(targetDir, target, profile, "goo_site_compiler.wasm"));
const manifest = Bun.TOML.parse(await Bun.file(resolve(repo, "Cargo.toml")).text());
const version = (manifest as { package: { version: string } }).package.version;

if (!process.argv.includes("--skip-compiler")) {
  const flags = [
    "-Clink-arg=-zstack-size=4194304",
    "-Clink-arg=--max-memory=268435456",
    "-Clink-arg=--initial-memory=16777216",
  ];
  // Panic locations survive stripping. Match the embedded runtime's
  // path remapping so builds don't expose the builder's home directory.
  for (const [prefix, alias] of [
    [process.env.HOME, "~"], [process.env.USERPROFILE, "~"],
    [process.env.CARGO_HOME, "cargo"], [process.env.RUSTUP_HOME, "rustup"], [repo, "."],
  ]) {
    if (prefix) flags.push(`--remap-path-prefix=${prefix}=${alias}`);
  }
  const build = Bun.spawnSync([
    "cargo", "build", "--locked", "--profile", profile,
    "--target", target, "-p", "goo-site-compiler",
  ], {
    cwd: repo, stdout: "inherit", stderr: "inherit",
    env: { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join("\x1f") },
  });
  if (!build.success) throw new Error("Failed to build the Goo browser compiler.");
}

const compile = compiler(await WebAssembly.compile(await wasm.arrayBuffer()));
const examples: Example[] = [];
for (const [id, title, group, summary, guide, python, sample] of definitions) {
  const file = id + ".goo";
  const local = Bun.file(resolve(site, "examples", file));
  const example = !sample && await local.exists() ? local : Bun.file(resolve(repo, "examples", sample?.path ?? file));
  const source = (await example.text()).split("#[test]")[0].trimEnd();
  const result = compile(source);
  if ("error" in result) throw new Error(file + "\n" + result.error);
  if (!sample?.local && (!result.pyc || !result.bytecode.length)) throw new Error(file + "\n" + result.python_error);
  if (sample?.kernel && !result.tile_plans?.[sample.kernel]) throw new Error("Missing kernel in " + file);
  if (sample?.focus && !result.hir.functions.some(fn => fn.name === sample.focus && fn.linked_function !== null)) {
    throw new Error("Missing " + sample.focus + " in " + file);
  }
  const output = python || sample?.local ? null : await run(result);
  // Show the opening trees before the browser downloads the compiler.
  const preview = ["squares", "add", "call_selection", "dispatch"].includes(id)
    ? { hir: result.hir, declaration: entryDeclaration(result) }
    : undefined;
  examples.push({
    id, file, title, group, summary, source, output, guide, python, preview,
    kernel: sample?.kernel, focus: sample?.focus, local: sample?.local,
  });
}

if (existsSync(dist)) {
  if (!existsSync(resolve(dist, ".nojekyll"))) throw new Error("Unrecognized site/dist directory");
  rmSync(dist, { recursive: true });
}
mkdirSync(assets, { recursive: true });
await Bun.write(resolve(dist, ".nojekyll"), "");
await Bun.write(resolve(assets, "compiler.wasm"), wasm);
await Bun.write(resolve(assets, "goo.png"), logo());
await Bun.write(resolve(assets, "valley.png"), landscape());
await Bun.write(resolve(assets, "valley-small.png"), landscape(true));
for (const name of ["geist", "geist-mono"]) {
  const folder = resolve(site, "node_modules/@fontsource-variable", name);
  await Bun.write(resolve(assets, name + "-license.txt"), Bun.file(resolve(folder, "LICENSE")));
}

const bundle = await Bun.build({
  entrypoints: ["src/app.ts", "src/worker.ts", "src/style.css"].map(entry => resolve(site, entry)),
  target: "browser",
  format: "esm",
  minify: true,
  outdir: assets,
});
if (!bundle.success) throw new AggregateError(bundle.logs, "Site bundle failed");

async function write(route: string, title: string, description: string, content: string) {
  await Bun.write(resolve(dist, route, "index.html"), page(route, title, description, content));
}

await write("", "Goo", "Use Python libraries, train PyTorch models and write TileLang kernels in Goo. Compile to CPython bytecode, WebAssembly or native code.", home(examples, version));
await write("playground/", "Playground", "Run Goo and inspect typed expressions, SSA control flow, IR, TileLang plans and CPython bytecode in your browser.", playground(examples));
await write("examples/", "Examples", "Explore Goo examples for Python, data analysis, TileLang, mixed targets and language features.", gallery(examples));
await write("start/", "Get started", "Build Goo, run your first program and import a Goo module from Python.", start());
await write("docs/", "Documentation", "Goo language and compiler guides, Python bindings, example projects and model training.", listGuides());
await write("rfcs/", "RFCs", "Search the design decisions behind Goo.", listProposals());
// RFCs also document rejected programs and superseded syntax. Only offer
// a playground for self-contained examples accepted by today's compiler.
let snippets = 0;
function preview(source: string) {
  const data = compile(source);
  if ("error" in data || !data.ir.functions.length) return;
  snippets++;
  if (data.tile_plans) return "plan";
  if (data.wasm && data.ir.entry !== null) return "output";
  return data.pyc ? "bytecode" : "mir";
}

for (const doc of [...documents, processDoc, ...proposals]) {
  const title = "number" in doc ? `RFC ${doc.number} · ${doc.title}` : doc.title;
  await write(doc.route, title, doc.summary.slice(0, 240), article(doc, preview));
}
console.log(`Built ${examples.length} examples, ${documents.length} guides and ${proposals.length} RFCs with ${snippets} playground links in site/dist`);
