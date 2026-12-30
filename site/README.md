# Goo for GitHub Pages

The [Goo website](https://clouds56-hello.github.io/goolang/) builds to
`site/dist/`. The home page, example gallery, RFC
index, guides and playground use relative links. The same files work at
a domain root and under a project path such as `/goolang/`.

## Build and preview locally

From the repository root, use stable Rust with rustup and Bun 1.4.4.

```sh
rustup target add wasm32-unknown-unknown
cd site
bun install --frozen-lockfile --ignore-scripts
bun run build
bun run preview
```

Open [the local preview](http://127.0.0.1:4173/goolang/). Set `PORT` to
change the port. The server listens only on loopback. Use HTTP so the
browser can load the worker and WebAssembly compiler.

A normal build recompiles the browser compiler when necessary. After
a complete build, use `bun run build --skip-compiler` for changes to the
pages or styles alone. Rebuild and reload the same preview to see edits.
The generator replaces the contents of `site/dist/`.

## Content and compiler

- The feature overview and gallery live in [the page templates](src/screens.ts).
  The [example list](src/examples.ts) reads from [site examples](examples/)
  and [repository examples](../examples/), including single source files
  from larger projects. The build checks each playground program and runs
  the portable examples in Wasm to obtain their output. The **Packages**
  filter links to setup instructions for projects with dependencies.
- The [reader](src/library.ts) builds one page per [guide](../docs/),
  project README and numbered [RFC](../rfcs/README.md). Register project
  folders in `sections` to link to these guides from other articles.
  The build checks the RFC index against the files, preserves later
  amendments and links back to source. Complete Goo examples accepted
  by the compiler can open in the playground.
- The [browser compiler](compiler/src/lib.rs) uses the same package checker,
  HIR, MIR, IR and emitters as `goo`. The full playground opens in **HIR**.
  The build includes the typed trees for **Sum of squares**, **Choosing
  a sum**, **Gradual typing** and **Multiple dispatch** so they appear
  before the compiler loads.
  In **Choosing a sum**, compare the targets of `cart.sum()` and
  `cart.::sum()` with the `std::iter::sum` label on the list. Edit the source and
  choose **Compile** to update the tree. Select an expression to highlight
  it in the editor. Switch to **MIR**, **IR** or **Bytecode** to follow
  the same function through lowering. A dropped declaration remains
  available in HIR. HIR, MIR and IR offer whole-package JSON downloads.
  Open **Branches and loops** to see typed SSA values and block arguments.
  Select a block label or value in MIR to locate its definition and
  highlight every reference. The listing matches `goo mir` and the
  download matches `goo mir --json`.
  To see a generic key requirement, open **Word counts**, choose **IR**
  and select `tally`. Its signature includes the inferred `where` clause.
  Raw JSON lists written and inferred requirements separately.
  The CPython listing includes offsets and operands for lowered functions.
  It omits inline caches, wrappers and module setup. The downloaded `.pyc`
  includes the entire module. Choose CPython 3.12, 3.13 or 3.14 to match
  the interpreter that will import it.
- **Kernel** lists the checked device operations from `goo tile --emit schedule`.
  Select a named buffer or numbered value to find its definition and
  uses within one candidate. For example, `acc` connects the allocation,
  clear, matrix product and output copy. **Raw JSON** and the download give the exact `goo tile` plan with
  default dimensions, flags and data type. Pick a kernel and a target.
  HIR shows symbolic buffer types and reads and writes in the selected
  source body. MIR, IR and Bytecode show the
  generated host launcher and its named plan load. Use **View kernel**
  to return to the selected schedule. Try **RMSNorm with TileLang** on CUDA and B200, or
  inspect the constants in **Tiled matrix multiplication**. The preview
  leaves the downloadable Python module unchanged. Follow the
  [TileLang guide](../docs/tilelang.md) to run the kernel locally.
  The [mixed classifier](../examples/mixed_pipeline) also needs native
  libraries, so it opens on `predict` in MIR and builds locally.
- A [worker](src/worker.ts) loads the compiler on demand. A single-file
  program can print to stdout or stderr through the [Wasm runner](src/compiler.ts).
  File and environment access and Python execution require a local host.
  The playground limits source to 32 KiB and printed output to 64 KiB.
  A ten-second deadline covers compilation and execution after loading.
- Edits stay in the browser. The share button includes source in the URL
  fragment. Anyone with that link can read the code. Opening a shared
  program requires a visitor action to run it.

## Verify the build

Run these commands from `site/` after building. The browser suite uses a
local Chromium executable and its own ephemeral loopback server. Set
`CHROMIUM_PATH` if the executable is outside `PATH`.

```sh
bun run tsc --noEmit
bun run test
bun run test:browser
```

To compare each listing, tile plan and downloadable binary with the CLI,
build the debug CLI from the same revision. Set `GOO_BIN` to an absolute
path to use another build.

```sh
cargo build --locked -p goolang --bin goo
bun run test:cli
```

Pass one or more interpreter paths to also compare the displayed
instructions with each CPython disassembler.

```sh
bun run test:cli python3.12 python3.13 python3.14
```

## Publish when ready

The [Publish Goo Pages workflow](../.github/workflows/pages.yml) runs only
when dispatched manually. Local builds and ordinary pushes leave the
live site unchanged.

1. Make the reviewed commits available on the default GitHub branch.
2. In the repository’s **Settings → Pages**, select **GitHub Actions** as
  the publishing source.
3. In **Actions → Publish Goo Pages**, select **Run workflow** on the
  reviewed branch. The build type-checks, generates and checks the static
  files. The deployment job publishes only the contents of `site/dist/`.
4. Follow the deployment URL and check the home page, a deep RFC link and
  a playground run.

The deployment uses GitHub’s [custom Pages workflow](https://docs.github.com/en/pages/getting-started-with-github-pages/using-custom-workflows-with-github-pages)
with a separate `github-pages` environment. Only the deployment job has
write access to Pages and the identity token.
