// Run with Bun from any directory. Optional interpreter paths select the
// CPython versions for the execution tests. The compiler never probes them.
import { existsSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { parseArgs } from "node:util";

const root = resolve(import.meta.dir, "..");
const { values, positionals } = parseArgs({
  args: Bun.argv.slice(2),
  options: {
    release: { type: "boolean" },
    offline: { type: "boolean" },
  },
  allowPositionals: true,
});

function run(args: string[], env: Record<string, string> = {}) {
  console.log("$", ...args);
  const result = Bun.spawnSync(args, {
    cwd: root,
    stdout: "inherit",
    stderr: "inherit",
    env: { ...process.env, ...env },
  });
  if (!result.success) process.exit(result.exitCode || 1);
}

function verifySources() {
  const listing = Bun.spawnSync(
    ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
    { cwd: root, stderr: "inherit" },
  );
  if (!listing.success) process.exit(1);
  const paths = listing.stdout.toString().split("\0").filter(Boolean);
  const errors: string[] = [];
  for (const path of paths) {
    // The index still lists the old path of an unstaged rename.
    const file = join(root, path);
    if (!existsSync(file)) continue;
    if (/\.py[wix]?$/.test(path) && !/^(tests|examples)\//.test(path)) {
      errors.push(`${path}: Python source belongs in tests or samples`);
    }
    if (!/\.(rs|goo|c|h|js|mjs|ts|pyi?|md|toml)$/.test(path)) continue;
    const source = readFileSync(file, "utf8");
    for (const [i, line] of source.split("\n").entries()) {
      const indent = line.match(/^[ \t]*/)?.[0] ?? "";
      if (indent.includes("\t") || indent.length % 2) {
        errors.push(`${path}:${i + 1}: use two spaces per indentation level`);
      }
      if (/[ \t]$/.test(line)) errors.push(`${path}:${i + 1}: trailing whitespace`);
    }
    if (!path.endsWith(".md")) continue;
    for (const match of source.matchAll(/\]\(([^)\s]+)\)/g)) {
      const href = match[1].split("#")[0];
      if (!href || /^[a-z]+:/i.test(href)) continue;
      if (!existsSync(resolve(root, dirname(path), decodeURIComponent(href)))) {
        errors.push(`${path}: missing link target ${href}`);
      }
    }
  }
  if (errors.length) {
    console.error(errors.join("\n"));
    process.exit(1);
  }
  console.log("Source layout, indentation and local links passed");
}

verifySources();
const flags = ["--locked"];
if (values.offline) {
  flags.push("--offline");
  process.env.CARGO_NET_OFFLINE = "true";
}
if (values.release) flags.push("--release");
run(["cargo", "fmt", "--all", "--check"]);
run(["cargo", "clippy", ...flags, "--all-targets", "--", "-D", "warnings"]);
run(["cargo", "clippy", ...flags, "-p", "goo-wasm-host", "--features", "extension", "--", "-D", "warnings"]);
run(["cargo", "clippy", ...flags, "-p", "goo-runtime", "--all-features", "--target", "wasm32-unknown-unknown", "--", "-D", "warnings"]);
run(["cargo", "doc", ...flags, "--no-deps"], {
  RUSTDOCFLAGS: [process.env.RUSTDOCFLAGS, "-D warnings"].filter(Boolean).join(" "),
});
run(["cargo", "build", ...flags]);
const interpreters = positionals.length
  ? positionals
  : [process.env.GOO_PYTHON || "python3"];
for (const [i, input] of interpreters.entries()) {
  const executable = Bun.which(input) ?? resolve(input);
  console.log("Execution tests using", executable);
  const tests = i === 0 ? [] : [
    "cli", "conformance", "python", "native_python", "extensions", "kernels",
  ].flatMap(name => ["--test", name]);
  run(["cargo", "test", ...flags, ...tests], { GOO_PYTHON: executable });
}
