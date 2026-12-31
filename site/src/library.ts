import { readdirSync, readFileSync, statSync } from "node:fs";
import { posix as path } from "node:path";
import { examples } from "./examples.ts";
import { icon } from "./icons.ts";
import { codeBlock, intro, repo, root } from "./layout.ts";
import { escape, highlight } from "./syntax.ts";

export interface Document {
  route: string;
  file: string;
  title: string;
  text: string;
  summary: string;
}

export interface Proposal extends Document {
  number: string;
  status: string;
  decision: string;
  opened: string;
}

type Guide = [id: string, title: string, summary: string, folder?: string];
const sections: { id: string; title: string; guides: Guide[] }[] = [
  { id: "language", title: "Language and compiler", guides: [
    ["language", "Language guide", "Learn about types, multiple dispatch, error handling and packages."],
    ["python", "Python interop", "Work with live Python containers, callbacks, libraries and subclasses."],
    ["primitives", "Python primitives", "Use numbers, strings, bytes and collections."],
    ["standard_library", "Standard library", "Explore files, iterators, JSON, statistics and more."],
    ["targets", "Compilation targets", "Choose Python, WebAssembly or native code for a package or a function."],
    ["native", "Native code", "Call Rust and C++ libraries and build native executables."],
    ["kernels", "CPU and CUDA kernels", "Write numeric kernels that work with buffers and tensors."],
    ["tilelang", "TileLang kernels", "Choose tile sizes, pipeline loops and override a schedule by device."],
    ["macros", "Macros", "Expand syntax at compile time."],
    ["compiler", "Compiler development", "Build, test and understand the compiler."],
    ["roadmap", "Roadmap", "Explore priorities for Python migration and training."],
  ] },
  { id: "projects", title: "Example projects", guides: [
    ["torch_layers", "A PyTorch layer", "Train an nn.Module and write a custom autograd function in Goo.", "examples/torch_layers"],
    ["mixed_pipeline", "A mixed classifier", "Combine CPython, native functions, TileLang and Wasm in one file.", "examples/mixed_pipeline"],
    ["transformer_kernels", "Transformer kernels", "Follow matrix multiplication, DeepSeek operations and FlashAttention through training.", "examples/transformer_kernels"],
    ["byte_lm", "A byte-level language model", "Prepare training data, swap in Goo attention and check a complete step against PyTorch.", "workloads/byte_lm"],
  ] },
  { id: "packages", title: "Data and model packages", guides: [
    ["numpy", "NumPy bindings", "Check live arrays, convert inputs and solve linear systems.", "packages/numpy"],
    ["polars", "Polars bindings", "Select columns and pass data between a DataFrame and NumPy.", "packages/polars"],
    ["native_bindings", "Native bindings", "Use Rust Polars and the NumPy C API from Goo.", "packages/native"],
    ["standalone", "Standalone arrays and data frames", "Run supported operations in native Goo or try the same packages from Python.", "packages/standalone"],
    ["tensors", "PyTorch tensors", "Check shape, dtype and device while keeping the original tensor.", "packages/tensors"],
    ["datasets", "Datasets", "Use dataset manifests and token files.", "packages/datasets"],
    ["bpe", "Byte-pair encoding", "Train a tokenizer and use it from Goo or Python.", "packages/bpe"],
  ] },
  { id: "training", title: "Training and profiling", guides: [
    ["byte_predictor", "PyTorch data loaders", "Move a model and its batch collator into Goo.", "workloads/byte_predictor"],
    ["causal_epoch", "Training loops", "Train an existing Python model from a Goo loop.", "workloads/causal_epoch"],
    ["rotary_lm", "Rotary decoder", "Load local Llama weights and train with PyTorch or Goo attention and SwiGLU kernels.", "workloads/rotary_lm"],
    ["rotary_train", "Rotary training", "Start an experiment and resume it from saved state.", "workloads/rotary_train"],
    ["attention_profile", "Attention on padded inputs", "Measure the effect of padding on attention.", "workloads/attention_profile"],
    ["loss_profile", "Vocabulary projection", "Measure the memory cost of projecting hidden states into logits.", "workloads/loss_profile"],
  ] },
];

function read(file: string) {
  return readFileSync(new URL("../../" + file, import.meta.url), "utf8").replaceAll("\r\n", "\n");
}

// These examples depend on other Goo files or native archives. Their
// guides show the complete build, including the package dependencies.
export const projects = [
  ["examples/batch_fit/src/fit.goo", "Fit training batches", "Filter a lazy Polars query and fit seconds per token with the NumPy and Polars bindings.", "python/#use-the-numpy-and-polars-bindings"],
  ["examples/native_statistics/src/main.goo", "Native statistics", "Link two Rust libraries. Compare a median from Rust Polars with a rate computed through the NumPy C API.", "native/#run-native-polars-and-numpy"],
  ["examples/model_neighbors/src/main.goo", "Standalone model search", "Rank models by latency and memory using native arrays and data frames. Run this example without Python.", "standalone/#run-goo-first"],
  ["workloads/byte_lm/src/attention.goo", "Train with Goo attention", "Replace attention in Byte LM and compare training with the original PyTorch model.", "byte_lm/#train-with-a-goo-attention-kernel"],
].map(([file, title, summary, guide]) => ({
  group: "Packages", file: file.split("/")[1], title, summary, guide, source: read(file),
}));

function files(folder: string) {
  return readdirSync(new URL("../../" + folder, import.meta.url)).filter(name => name.endsWith(".md"));
}

const index = read("rfcs/README.md");
export const processDoc: Document = {
  title: "The RFC process",
  text: index.split("\n## Index")[0],
  route: "rfcs/process/",
  file: "rfcs/README.md",
  summary: "How to propose and review a language change.",
};

export const documents: Document[] = sections.flatMap(section =>
  section.guides.map(([id, , summary, folder]) => {
    const file = folder ? folder + "/README.md" : "docs/" + id + ".md";
    const text = read(file);
    return { route: `docs/${id}/`, file, title: text.split("\n")[0].slice(2), text, summary };
  })
);
const guideFiles = new Set(documents.map(doc => doc.file));
if (new Set(documents.map(doc => doc.route)).size !== documents.length) throw new Error("Duplicate guide route");
for (const name of files("docs")) {
  if (!guideFiles.has("docs/" + name)) throw new Error("Add a guide link for docs/" + name);
}

export const proposals: Proposal[] = Array.from(
  index.matchAll(/^\| \[(\d{4})\]\(([\w-]+\.md)\) \| (.+?) \| (.+?) \|$/gm),
  ([, number, name, subject, decision]) => {
    const file = "rfcs/" + name;
    const text = read(file);
    const opened = text.match(/^\*\*Opened\*\* (\d{4}-\d{2}-\d{2})/m)?.[1];
    const status = decision.split(/[ ,]/)[0];
    if (!opened || !text.startsWith("# RFC " + number) || !text.includes("**Status** " + status)) {
      throw new Error("Check the RFC metadata in " + file);
    }
    const summary = (text.split("\n## Problem\n")[1] || "").trim().split("\n\n")[0]
      .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1").replace(/[`*]/g, "").replace(/\s+/g, " ");
    return {
      file, number, status, decision, opened, text, summary,
      title: subject.replaceAll("`", ""), route: "rfcs/" + number + "/",
    };
  },
).sort((a, b) => b.number.localeCompare(a.number));

const routes = new Map([...documents, ...proposals, processDoc].map(doc => [doc.file, doc.route]));
if (new Set(proposals.map(doc => doc.number)).size !== proposals.length ||
  files("rfcs").some(file => file !== "0000-template.md" && !routes.has("rfcs/" + file))) {
  throw new Error("Numbered RFCs must appear exactly once in rfcs/README.md");
}

// All site URLs are relative to the current article. Repository files that
// aren't articles (tests, examples and source) open at their GitHub paths.
function link(doc: Document, href: string) {
  if (/^https?:\/\//.test(href)) return href;
  if (/^[a-z]+:|^\/\//i.test(href)) throw new Error("Unsupported link in " + doc.file + " " + href);
  const [target, anchor] = href.split("#");
  const file = target ? path.normalize(path.join(path.dirname(doc.file), decodeURIComponent(target))) : doc.file;
  const fragment = anchor ? "#" + anchor : "";
  if (file === processDoc.file && anchor === "index") return root(doc.route) + "rfcs/#index";
  if (file === doc.file && fragment) return fragment;
  const local = routes.get(file) ?? routes.get(path.join(file, "README.md"));
  if (local) return root(doc.route) + local + fragment;
  const stat = statSync(new URL("../../" + file, import.meta.url));
  return repo + (stat.isDirectory() ? "/tree/main/" : "/blob/main/") + file + fragment;
}

function unescape(source: string) {
  return source.replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&quot;", '"')
    .replaceAll("&#39;", "'").replaceAll("&amp;", "&");
}

type Preview = (source: string) => "output" | "bytecode" | "mir" | "plan" | undefined;

function render(doc: Document, markdown: string, preview?: Preview) {
  let block = 0;
  return Bun.markdown.html(markdown, { headings: { ids: true }, noHtmlBlocks: true, noHtmlSpans: true })
    .replace(/href="([^"]+)"/g, (_, href) => `href="${escape(link(doc, unescape(href)))}"`)
    .replace(/<pre><code(?: class="language-(\w+)")?>([\s\S]*?)<\/code><\/pre>/g, (_, lang, encoded) => {
      const source = unescape(encoded.trimEnd());
      const goo = lang === "rust" || lang === "goo";
      const tab = goo && /\b(?:fn main|pub fn \w+|pub type \w+:)/.test(source) ? preview?.(source) : undefined;
      const number = ++block;
      const url = tab ? `${root(doc.route)}playground/?from=${doc.route}&block=${number}&tab=${tab}#code=${encodeURIComponent(source)}` : "";
      const body = goo ? highlight(source)
        : lang === "python" || lang === "pyi" ? highlight(source, "python") : escape(source);
      return codeBlock(body, "", url, tab ? number : 0);
    })
    .replace(/<table>[\s\S]*?<\/table>/g, table => `<div class="table-wrap" tabindex="0">${table}</div>`);
}

export function listGuides() {
  return `<section class="wrap primary">
    ${intro("Documentation", "New to Goo? " + '<a href="../start/">Get started</a> with the compiler and a first program.')}
    <nav class="guide-nav" aria-label="Documentation topics">${sections.map(section =>
      `<a href="#${section.id}">${section.title}</a>`).join("")}</nav>
    ${sections.map(({ id, title, guides }) => `<section class="guide-group" aria-labelledby="${id}">
      <h2 id="${id}">${title}</h2>
      <div class="guide-list">${guides.map(([slug, name, summary]) => `<a href="./${slug}/">
        ${icon("book", 22)}<div><h3>${name}</h3><p>${summary}</p></div>
      </a>`).join("")}</div>
    </section>`).join("")}
  </section>`;
}

export function badge(status: string) {
  return `<span class="status" data-value="${escape(status)}">${escape(status)}</span>`;
}

export function proposalLink(doc: Proposal, base: string) {
  const snippet = doc.summary.slice(0, 380);
  return `<a href="${base + doc.route}" class="proposal" data-search="${escape(snippet)}" data-status="${doc.status}">
    <span class="mono">${doc.number}</span>
    <span class="subject">${escape(doc.title)}</span>
    ${badge(doc.status)}
    <time datetime="${doc.opened}">${doc.opened}</time>
  </a>`;
}

export function listProposals() {
  const statuses = Array.from(new Set(proposals.map(p => p.status)));
  return `<section class="wrap primary" id="index">
    ${intro("RFCs", 'Read the design decisions behind Goo or learn <a href="./process/">how to propose a change</a>.')}
    <div class="filters">
      <label class="search">${icon("search")}<input id="query" type="search" aria-label="Search RFCs" placeholder="Search by number, title or keyword"></label>
      <label class="choice"><select id="status" aria-label="Filter by status">
        <option value="">All statuses</option>${statuses.map(s => `<option>${s}</option>`).join("")}
      </select>${icon("chevron", 16)}</label>
      <label class="choice"><select id="order" aria-label="Sort by RFC number">
        <option value="">Newest first</option><option value="oldest">Oldest first</option>
      </select>${icon("chevron", 16)}</label>
    </div>
    <p class="count" aria-live="polite" id="count">${proposals.length} RFCs</p>
    <div id="proposals">${proposals.map(p => proposalLink(p, "../")).join("")}</div>
    <div id="none" class="empty" hidden>No matching RFCs. <button type="button" class="text-link">Clear filters</button></div>
    <nav aria-label="RFC pages" id="pagination"></nav>
  </section>`;
}

// Keep design notes connected to complete, current programs. Some RFC
// snippets are intentionally incomplete or show rejected syntax.
const related: Record<string, string[]> = {
  "0304": ["exceptions"],
  "0305": ["shared_dict"],
  "0306": ["live_batch"],
  "0307": ["dispatch", "array_dispatch"],
  "0308": ["numpy_polars"],
  "0309": ["batch_fit"],
  "0310": ["native_statistics"],
  "0311": ["model_neighbors"],
  "0312": ["model_neighbors"],
  "0313": ["rms_norm"],
  "0314": ["tile_matmul", "deepseek", "flash_attention", "flash_backward"],
  "0315": ["mixed_pipeline"],
  "0316": ["tile_matmul"],
  "0317": ["flash_attention", "flash_backward"],
  "0318": ["torch_layers"],
  "0319": ["tile_matmul", "rms_norm"],
  "0320": ["torch_autograd"],
  numpy: ["array_dispatch", "numpy_polars"],
  polars: ["numpy_polars", "batch_fit"],
  tilelang: ["rms_norm", "tile_matmul", "flash_attention", "flash_backward"],
  targets: ["mixed_pipeline"],
  transformer_kernels: ["tile_matmul", "deepseek", "flash_attention", "flash_backward", "torch_autograd"],
  byte_lm: ["flash_attention", "flash_backward"],
  rotary_lm: ["llama_step", "flash_attention", "flash_backward", "deepseek"],
  torch_layers: ["torch_layers", "torch_autograd"],
  mixed_pipeline: ["mixed_pipeline"],
};

function relatedExamples(doc: Document) {
  const ids = related[doc.route.split("/")[1]];
  if (!ids) return "";
  const links = ids.map(id => {
    const project = projects.find(p => p.file === id);
    const example = examples.find(([name]) => name === id);
    if (!project && !example) throw new Error("Missing example " + id);
    const label = project ? project.title : example![1];
    const path = project ? "docs/" + project.guide : "playground/?example=" + id;
    return `<a href="${root(doc.route) + path}">${icon(project ? "book" : "code", 17)}${escape(label)}</a>`;
  });
  return `<nav class="related-examples" aria-label="Related examples">${links.join("")}</nav>`;
}

export function article(doc: Document | Proposal, preview?: Preview) {
  const proposal = "number" in doc ? doc : null;
  const isGuide = doc.route.startsWith("docs/");
  const base = root(doc.route);
  const file = repo + "/blob/main/" + doc.file;
  let text = doc.text.replace(/^#[^\n]*\n+/, "");
  let meta = "";
  let adjacent = "";
  if (proposal) {
    const index = proposals.indexOf(proposal);
    adjacent = [proposals[index + 1], proposals[index - 1]].map((other, i) => other ?
      `<a href="${base + other.route}"><small>${i ? "Next" : "Previous"} · RFC ${other.number}</small>${escape(other.title)}</a>` : ""
    ).join("");
    const statusLine = text.split("\n")[0].replace("**Status** ", "");
    text = text.replace(/^\*\*Status\*\* .+\n\*\*Opened\*\* .+\n/, "");
    // The index includes retrospective status notes that can be more
    // recent than an earlier decision's own header.
    const notes = [proposal.decision, statusLine].filter((note, index, all) =>
      note !== proposal.status && all.indexOf(note) === index
    );
    const revisions = notes.map(note => render(doc, note)).join("");
    meta = `<div class="metadata">${badge(proposal.status)}
      <span>Opened <time datetime="${proposal.opened}">${proposal.opened}</time></span>
    </div>${revisions ? `<div class="revisions">${revisions}</div>` : ""}`;
  }
  const html = render(doc, text, preview);
  const sections = Array.from(html.matchAll(/<h2 id="([^"]+)">(.*?)<\/h2>/g),
    ([, id, name]) => `<a href="#${id}">${name.replace(/<[^>]+>/g, "")}</a>`).join("");
  const toc = sections && `<nav aria-label="On this page" class="contents">
    <div>On this page</div>${sections}
  </nav>`;
  const label = isGuide ? "Docs" : "RFCs";
  return `<div class="wrap reading">
    <article class="prose">
      <div class="crumbs"><a href="../">${label}</a><span>/</span>${proposal ? "RFC " + proposal.number : isGuide ? "Guide" : "Process"}</div>
      <h1>${escape(doc.title)}</h1>${meta}
      ${relatedExamples(doc)}
      ${sections ? `<details class="contents-compact"><summary>On this page</summary>${sections}</details>` : ""}
      ${html}
      <a class="source" href="${file}">${icon("github", 18)} View source on GitHub</a>
      ${adjacent ? `<nav aria-label="Related RFCs" class="adjacent">${adjacent}</nav>` : ""}
    </article>
    <aside>${toc}</aside>
  </div>`;
}
