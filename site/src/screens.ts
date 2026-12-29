import { defaultTab, type Example } from "./examples.ts";
import { action, icon } from "./icons.ts";
import { motif, scene } from "./illustrations.ts";
import { codeBlock, intro, repo } from "./layout.ts";
import { proposalLink, proposals } from "./library.ts";
import { treeMarkup, typedTree } from "./listing.ts";
import { escape, highlight, json, lineNumbers } from "./syntax.ts";

function editor(examples: Example[], compact = false) {
  const initial = examples[0];
  const preview = compact ? undefined : initial.preview;
  const active = preview ? "hir" : "output";
  const actionLabel = preview ? "Compile" : "Run";
  const result = preview
    ? treeMarkup(typedTree(preview.hir, preview.declaration))
    : escape(initial.output ?? "");
  const tabs = ["Output", "HIR", "MIR", "IR", "Bytecode"];
  const select = (id: string, label: string, options: string) =>
    `<label class="choice"><select id="${id}" aria-label="${label}">${options}</select>${icon("chevron", 16)}</label>`;
  return `<div class="editor ${compact ? "compact" : "full"}" data-editor>
    <div class="source-pane">
      <div class="toolbar">
        <div class="file-select">
          ${icon("code", 20)}
          ${select("example", "Choose an example", examples.map(item =>
            `<option value="${item.id}">${item.file}</option>`).join(""))}
        </div>
        <div class="actions">
          ${action("reset", "Reset source", compact ? 'id="reset" hidden' : 'id="reset"')}
          ${action("copy", "Copy source", 'id="copy"')}
          ${compact ?
            `<a id="expand" class="icon-button" aria-label="Open in playground" title="Open in playground" href="./playground/">${icon("expand", 18)}</a>` :
            action("link", "Copy playground link", 'id="share"')}
          <button type="button" class="run" id="run" title="${actionLabel} (Ctrl or ⌘ + Enter)">${icon("run", 17)} ${actionLabel}</button>
        </div>
      </div>
      <div class="code-area">
        <pre id="lines" aria-hidden="true">${lineNumbers(initial.source)}</pre>
        <div class="editing">
          <pre id="colors" aria-hidden="true">${highlight(initial.source)}</pre>
          <textarea id="source" aria-label="Goo source code" wrap="off" autocapitalize="off" autocomplete="off" autocorrect="off" spellcheck="false" maxlength="32768">${escape(initial.source)}</textarea>
        </div>
      </div>
    </div>
    <div class="results">
      <div class="result-head">
        <div role="tablist" aria-label="Compiler output">
          ${tabs.map(tab => {
            const id = tab.toLowerCase();
            return `<button type="button" id="tab-${id}" role="tab" aria-controls="result" aria-selected="${id === active}" tabindex="${id === active ? "0" : "-1"}">${tab}</button>`;
          }).join("")}
        </div>
        <div class="actions">
          ${action("copy", "Copy result", 'id="copy-result"')}
          ${compact ? "" : action("download", "Download result", 'id="download" hidden')}
        </div>
      </div>
      <div id="inspector" hidden>
        ${select("function", "Function", "")}
        ${select("version", "CPython bytecode version", [14, 13, 12].map(n =>
          `<option value="${n}">CPython 3.${n}</option>`).join(""))}
        ${select("format", "IR format", '<option value="steps">Instructions</option><option value="json">Raw JSON</option>')}
      </div>
      <div id="result" role="tabpanel" aria-labelledby="tab-${active}" data-tab="${active}" tabindex="0">
        <span id="prompt"${preview ? " hidden" : ""}>${icon("prompt", 18)}</span>
        <pre id="result-text">${result}</pre>
      </div>
      <span role="status" id="editor-status" class="sr-only"></span>
    </div>
    <script id="examples" type="application/json">${json(examples)}</script>
  </div>
  <noscript>Enable JavaScript to edit and compile Goo in this browser.</noscript>`;
}

const features = [
  ["python", "Python interop", "Import Python libraries in Goo and call compiled Goo functions from your existing Python code.", "python/"],
  ["types", "Gradual typing", "Use Python’s dynamic behavior for untyped parameters. Add annotations to check inputs and results.", "python/#start-without-annotations"],
  ["layers", "Multiple targets", "Emit CPython bytecode, or compile portable code to WebAssembly and native machine code.", "targets/"],
  ["chain", "Uniform calls", "Use <code>x.sum()</code> to prefer a method, <code>x.::sum()</code> for the function in scope or <code>x.std::iter::sum()</code> for the standard operation.", "language/#uniform-calls"],
  ["puzzle", "Structural interfaces", "Describe the operations a function needs. A Goo value or Python object can satisfy the same interface.", "language/#structural-interfaces"],
  ["package", "Package compilation", "Declare functions in any order across a package. Use explicit imports to bring names into each module.", "language/#packages-and-names"],
  ["leaf", "Garbage collection", "Keep using a value after passing it to a function or capturing it in a closure. Goo reclaims unused values.", "language/#source-and-values"],
  ["match", "Pattern matching", "Match enum variants, ranges and list contents. Bind just the pieces you need inside each branch.", "language/#named-data-and-matching"],
  ["wand", "Macros and attributes", "Use <code>#debug</code> to inspect an expression or add <code>#[trace]</code> to a function to log each call.", "macros/"],
] as const;

export function home(examples: Example[], version: string) {
  return `<section class="hero" aria-labelledby="headline">
    ${scene()}
    <div class="wrap hero-grid">
      <div class="intro-copy">
        <div class="headline"><h1 id="headline">Goo</h1><span class="version">v${escape(version)}</span></div>
        <p>A language for the Python ecosystem. Add types as you go and compile to CPython bytecode, WebAssembly, or native code.</p>
        <div class="cta">
          <a class="button blue" href="./start/">${icon("book")}Get started</a>
          <a class="button" href="./playground/">${icon("terminal")}Playground</a>
        </div>
      </div>
      <div class="demo">${editor(examples, true)}</div>
    </div>
  </section>
  <section id="features" class="wrap front-block">
    <div class="block-head"><h2>Core features</h2><a href="./docs/language/">${icon("book", 18)}Language guide</a></div>
    <div class="features">${features.map(([art, name, description, path]) =>
      `<a href="./docs/${path}">
        <div class="feature-title">${motif(art)}<h3>${name}</h3></div>
        <p>${description}</p>
      </a>`).join("")}
    </div>
  </section>
  <section class="wrap front-block">
    <div class="block-head"><h2>Recent RFCs</h2><a href="./rfcs/">${icon("list", 18)}All RFCs</a></div>
    ${proposals.slice(0, 3).map(doc => proposalLink(doc, "./")).join("")}
  </section>`;
}

export function playground(examples: Example[]) {
  return `<section class="wrap primary playground">
    <div class="block-head">
      <h1>Playground</h1>
      <a href="../examples/">${icon("code", 18)}Browse examples</a>
    </div>
    ${editor(examples)}
    <div class="editor-help">
      <p>${icon("cpu", 18)}<span id="editor-hint">Select a row to highlight its source.</span></p>
      <p><kbd>Ctrl</kbd> or <kbd>⌘</kbd> + <kbd>Enter</kbd> <span id="shortcut-action">to compile</span></p>
    </div>
    <section class="explain">
      <h2 id="sample-title">${escape(examples[0].title)}</h2>
      <p id="sample-description">${escape(examples[0].summary)}</p>
      <div id="python-help" hidden></div>
      <a id="guide" class="inline-link" href="../docs/${examples[0].guide}">${icon("book", 18)}Read the guide</a>
    </section>
    <details class="more">
      <summary>How the playground works</summary>
      <p>Run executes a single Goo file as WebAssembly. The browser captures standard output and error. It has no Python interpreter, file access or command-line arguments. Python modules can still be compiled here.</p>
      <p>HIR stands for high-level intermediate representation. Its tree shows expressions with their types, conversions and resolved calls. Select a row to locate its source. Functions removed during linking remain visible here.</p>
      <p>MIR shows control flow before the compiler reuses local slots. Each value such as <code>%3</code> has a single definition. Select a value to find its definition or a block such as <code>bb2</code> to follow a branch. Try <a href="?example=ssa">Branches and loops</a>.</p>
      <p>IR shows the instructions after slot allocation. In HIR, MIR and IR you can choose a function or select Raw JSON for the whole package.</p>
      <p>Bytecode shows the CPython instructions for each compiled function, with byte offsets. Inline caches, module setup and Python wrappers are omitted from the listing. The downloadable .pyc contains the full module. Match the selected CPython version to your interpreter.</p>
      <p>Files are limited to 32 KiB, with 64 KiB of printed output. Use the <a href="../start/">Goo CLI</a> for larger packages.</p>
    </details>
  </section>`;
}

export function gallery(examples: Example[]) {
  const groups = [...new Set(examples.map(item => item.group))].sort();
  return `<section class="wrap primary">
    ${intro("Examples", "Run Goo in your browser or explore typed expressions and CPython bytecode. Open any example to edit it.")}
    <div class="filters library-filters">
      <div class="group-filters" role="group" aria-label="Filter examples">
        ${["All", ...groups].map(group => `<button type="button" aria-pressed="${group === "All"}">${group}</button>`).join("")}
      </div>
      <label class="search">${icon("search")}<input type="search" id="query" aria-label="Search examples" placeholder="Search examples"></label>
    </div>
    <div id="gallery">${examples.map(item => `<article data-group="${item.group}">
      <div class="sample-preview" aria-hidden="true">
        <pre>${highlight(item.source.split("\n").slice(0, 6).join("\n"))}</pre>
      </div>
      <div class="sample-info">
        <div class="sample-label">${item.group} <span>${item.file}</span></div>
        <h2><a class="sample-link" href="../playground/?example=${item.id}">${escape(item.title)}</a></h2>
        <p>${escape(item.summary)}</p>
        <span class="open">${defaultTab(item) === "mir" ? icon("cpu", 17) + "Inspect MIR" : item.preview ? icon("cpu", 17) + "Inspect HIR" : item.python ? icon("cpu", 17) + "Inspect bytecode" : icon("terminal", 17) + "Open in playground"}</span>
      </div>
    </article>`).join("")}</div>
    <div id="none" class="empty" hidden>No matching examples. <button type="button" class="text-link">Clear filters</button></div>
  </section>`;
}

export function start() {
  return `<section class="wrap start prose primary">
    <h1>Get started</h1>
    <p class="lead">Try Goo in the <a href="../playground/">playground</a> or build the compiler locally to run a package and import it from Python.</p>
    <h2>Build the compiler</h2>
    <p>You’ll need Git and a recent stable Rust toolchain with rustup. Goo uses the WebAssembly target to build its managed runtime. These commands assume a POSIX shell.</p>
    ${codeBlock(escape(`git clone ${repo}.git
cd goolang
rustup target add wasm32-unknown-unknown
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"`), "Shell")}
    <h2>Run a program</h2>
    <p>Goo runs programs on CPython by default. With CPython 3.14 available as <code>python3</code>, run the hello example from your checkout.</p>
    ${codeBlock("goo run examples/hello.goo", "Shell")}
    <p>You should see <code>Hello, Goolang!</code>. For CPython 3.12 or 3.13, add the matching <code>--python-version</code> flag. To run the same program on WebAssembly, install Bun or Node.js and add <code>-t wasm</code>.</p>
    <h2>Call Goo from Python</h2>
    <p>Save this as <code>add.goo</code>. The <code>pub</code> keyword makes the function available to Python.</p>
    ${codeBlock(highlight("pub fn add(a, b) {\n  a + b\n}"), "add.goo")}
    <p>Choose a bytecode version that matches your interpreter. This example uses CPython 3.14. For 3.12 or 3.13, change both version numbers.</p>
    ${codeBlock(escape(`goo build add.goo --python-version 3.14 -o add.pyc
python3.14 -c 'import add; print(add.add(20, 22))'`), "Shell")}
    <p>Python prints <code>42</code>. Try passing two strings, or <a href="../playground/?example=add&amp;tab=hir">compare the three additions in HIR</a>.</p>
    <h2>Keep exploring</h2>
    <p>Learn about <a href="../docs/language/#packages-and-names">packages and modules</a>, call <a href="../docs/python/">a Python library</a> from Goo or browse <a href="../examples/">more examples</a>.</p>
  </section>`;
}
