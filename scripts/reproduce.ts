// Compare two local compiler builds, then run the bytes that matched.
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";

const root = resolve(import.meta.dir, "..");
const formats = ["3.12", "3.13", "3.14"];
const runners = ["bun", "node"] as const;

// Members of a package's src/ directory are compiled as one unit.
// Nested manifests start new packages even inside a source tree.
export function discoverExamples(root: string) {
  const examples: string[] = [];
  function visit(folder: string, members: boolean) {
    const entries = readdirSync(join(root, folder), { withFileTypes: true });
    const manifest = entries.some(e => e.isFile() && e.name === "Goo.toml");
    if (manifest) examples.push(join(folder, "Goo.toml"));
    for (const entry of entries) {
      const path = join(folder, entry.name);
      if (entry.isDirectory()) {
        // Keep generated build directories out of the input set.
        if (!members && entry.name === "build") continue;
        visit(path, manifest ? entry.name === "src" : members);
      } else if (entry.isFile() && entry.name.endsWith(".goo") && (!members || manifest)) {
        examples.push(path);
      }
    }
  }
  visit("", false);
  return examples.sort();
}

function run(args: string[], env: Record<string, string> = {}) {
  const result = Bun.spawnSync(args, {
    stdout: "pipe",
    stderr: "pipe",
    env: { ...process.env, ...env },
  });
  if (!result.success) {
    const command = args.map(arg => arg.includes("\n") ? "<host>" : arg).join(" ");
    throw new Error(`${command} exited with ${result.signalCode || result.exitCode}\n` +
      result.stdout.toString() + result.stderr.toString());
  }
  return result.stdout;
}

function interpreter(input: string) {
  const path = Bun.which(input) ?? resolve(input);
  const output = run([path, "-I", "-S", "--version"]).toString().trim();
  const version = /^Python (\d+\.\d+)\.\d+\S*$/.exec(output)?.[1];
  if (!version || !formats.includes(version)) {
    throw new Error(`Unsupported interpreter ${path} (${output}). Use CPython ${formats.join(", ")}.`);
  }
  return { path, version };
}

export function compareBytes(label: string, a: Buffer, b: Buffer) {
  if (a.equals(b)) return;
  const index = a.findIndex((value, i) => value !== b[i]);
  const offset = index === -1 ? a.length : index;
  throw new Error(`${label} differs at byte ${offset} (lengths ${a.length} and ${b.length})`);
}

type Checkout = { examples: string; compiler: string };
type Python = ReturnType<typeof interpreter>;

function command(checkout: Checkout, selector: string, action: string) {
  return [checkout.compiler, action, join(checkout.examples, selector)];
}

// Give each output an independent name. Different directories can use
// the same package name, and a manifest can rename its directory.
function buildPair(debug: Checkout, release: Checkout, selector: string, out: string, target = "wasm") {
  const python = formats.includes(target);
  const format = python ? `py${target}.pyc` : target;
  const flags = python ? ["-t", "python", "--python-version", target] : ["-t", target];
  function build(checkout: Checkout, mode: string) {
    const path = join(out, `${mode}.${format}`);
    run([...command(checkout, selector, "build"), ...flags, "-o", path]);
    return path;
  }
  const a = build(debug, "debug");
  const b = build(release, "release");
  compareBytes(`${selector} ${format}`, readFileSync(a), readFileSync(b));
  return b;
}

function execute(selector: string, wasm: string, bytecode: Map<string, string>, hosts: Python[], native?: string) {
  const module = new WebAssembly.Module(readFileSync(wasm));
  const app = WebAssembly.Module.exports(module).some(e => e.kind === "function" && e.name === "_start");
  let stdout = Buffer.alloc(0);
  if (app) {
    const host = readFileSync(join(root, "src/wasm/run.js"), "utf8");
    stdout = run([runners[0], "-e", host, wasm]);
    compareBytes(`${selector} stdout on Node`, stdout, run([runners[1], "-e", host, wasm]));
    if (native) compareBytes(`${selector} native stdout`, stdout, run([native]));
  }
  // Loading a Python library must also succeed and produce no output.
  for (const { path, version } of hosts) {
    const bytes = run([path, "-I", "-S", bytecode.get(version)!]);
    compareBytes(`${selector} stdout on ${path}`, stdout, bytes);
  }
  return app;
}

function testPair(debug: Checkout, release: Checkout, selector: string, hosts: Python[], native: boolean) {
  const left = command(debug, selector, "test");
  const right = command(release, selector, "test");
  const names = run([...left, "--list"]);
  compareBytes(`${selector} test list`, names, run([...right, "--list"]));
  if (!names.length) return 0;
  const nativeReport = native ? run([...right, "-t", "native"]) : undefined;
  for (const { path, version } of hosts) {
    // Each goo test invocation also checks Wasm against Python.
    const flags = ["--python-version", version];
    const a = run([...left, ...flags], { GOO_JS: runners[0], GOO_PYTHON: path });
    const b = run([...right, ...flags], { GOO_JS: runners[1], GOO_PYTHON: path });
    compareBytes(`${selector} test report on ${path}`, a, b);
    if (nativeReport) compareBytes(`${selector} native test report`, b, nativeReport);
  }
  return names.toString().trimEnd().split("\n").length;
}

export function reproduce(debug: Checkout, release: Checkout, inputs: string[], native = false) {
  const examples = discoverExamples(release.examples);
  // Both checkouts must cover exactly the same selectors.
  const other = discoverExamples(debug.examples);
  if (!examples.length) throw new Error("No examples found");
  if (examples.join("\0") !== other.join("\0")) {
    const missing = examples.filter(path => !other.includes(path));
    const extra = other.filter(path => !examples.includes(path));
    throw new Error(`Different examples in debug checkout. Missing [${missing}], extra [${extra}]`);
  }
  const python = inputs.map(interpreter);
  if (!python.length) throw new Error("Select at least one CPython interpreter");
  const out = mkdtempSync(join(tmpdir(), "goo-examples-"));
  let binaries = 0;
  let apps = 0;
  let suites = 0;
  let tests = 0;
  try {
    for (const [index, selector] of examples.entries()) {
      const folder = join(out, String(index));
      const wasm = buildPair(debug, release, selector, folder);
      const bytecode = new Map<string, string>();
      for (const version of formats) {
        bytecode.set(version, buildPair(debug, release, selector, folder, version));
      }
      const machineCode = native ? buildPair(debug, release, selector, folder, "native") : undefined;
      binaries += 1 + bytecode.size + Number(native);
      const app = execute(selector, wasm, bytecode, python, machineCode);
      // Each suite builds its own programs. Release this example's
      // artifacts before starting the suite or compiling the next one.
      rmSync(folder, { recursive: true, force: true });
      if (app) apps++;
      const count = testPair(debug, release, selector, python, native);
      if (count) suites++;
      tests += count;
      console.log(`Verified ${selector} (${app ? "application" : "library"})`);
    }
  } finally {
    rmSync(out, { recursive: true, force: true });
  }
  const libraries = examples.length - apps;
  const hosts = runners.length + python.length + Number(native);
  return { binaries, apps, libraries, suites, tests, hosts };
}

if (import.meta.main) {
  const { positionals, values } = parseArgs({
    args: Bun.argv.slice(2),
    options: { "debug-root": { type: "string" }, native: { type: "boolean" }, help: { type: "boolean" } },
    allowPositionals: true,
  });
  if (values.help) {
    console.log("bun run scripts/reproduce.ts [--native] [--debug-root CHECKOUT] [python3.12 python3.13 python3.14]");
    console.log("Compare prebuilt debug and release compilers. The debug checkout defaults to this one.");
    process.exit(0);
  }
  const checkout = (source: string, profile: string) => ({
    examples: join(source, "examples"),
    compiler: join(source, "target", profile, "goo"),
  });
  const debug = checkout(resolve(values["debug-root"] ?? root), "debug");
  const release = checkout(root, "release");
  const inputs = positionals.length ? positionals : [process.env.GOO_PYTHON || "python3"];
  const { binaries, apps, libraries, suites, tests, hosts } = reproduce(debug, release, inputs, values.native);
  console.log(`Compared ${binaries} binaries for ${apps} applications and ${libraries} libraries.`);
  console.log(`Ran applications on ${hosts} hosts and ${tests} tests in ${suites} suites.`);
}
