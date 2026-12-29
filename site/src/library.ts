import { readdirSync, readFileSync, statSync } from "node:fs";
import { posix as path } from "node:path";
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

export const guides = [
  ["language", "Language guide", "Values, functions, interfaces, modules and packages."],
  ["python", "Python interop", "Call Python libraries and expose Goo modules to Python."],
  ["primitives", "Python primitives", "Numbers, strings, bytes and collections."],
  ["standard_library", "Standard library", "Files, iterators, JSON, statistics and more."],
  ["targets", "Compilation targets", "Build, run and embed a Goo package."],
  ["native", "Native code", "Build native executables and shared libraries."],
  ["kernels", "CPU and CUDA kernels", "Write and launch numeric kernels."],
  ["tilelang", "TileLang kernels", "Write tiled kernels in Goo and call them from a Python module."],
  ["macros", "Macros", "Expand syntax at compile time."],
  ["compiler", "Compiler development", "Build, test and understand the compiler."],
  ["roadmap", "Roadmap", "Explore priorities for Python migration and training."],
];

function read(file: string) {
  return readFileSync(new URL("../../" + file, import.meta.url), "utf8").replaceAll("\r\n", "\n");
}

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

export const documents: Document[] = files("docs").sort().map(name => {
  const file = "docs/" + name;
  const slug = name.slice(0, -3);
  const guide = guides.find(([id]) => id === slug);
  if (!guide) throw new Error("Add a guide link for " + file);
  const text = read(file);
  return { route: `docs/${slug}/`, file, title: text.split("\n")[0].slice(2), text, summary: guide[2] };
});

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
  const local = routes.get(file);
  if (local) return root(doc.route) + local + fragment;
  const stat = statSync(new URL("../../" + file, import.meta.url));
  return repo + (stat.isDirectory() ? "/tree/main/" : "/blob/main/") + file + fragment;
}

function unescape(source: string) {
  return source.replaceAll("&lt;", "<").replaceAll("&gt;", ">").replaceAll("&quot;", '"')
    .replaceAll("&#39;", "'").replaceAll("&amp;", "&");
}

type Preview = (source: string) => "output" | "bytecode" | undefined;

function render(doc: Document, markdown: string, preview?: Preview) {
  let block = 0;
  return Bun.markdown.html(markdown, { headings: { ids: true }, noHtmlBlocks: true, noHtmlSpans: true })
    .replace(/href="([^"]+)"/g, (_, href) => `href="${escape(link(doc, unescape(href)))}"`)
    .replace(/<pre><code(?: class="language-(\w+)")?>([\s\S]*?)<\/code><\/pre>/g, (_, lang, encoded) => {
      const source = unescape(encoded.trimEnd());
      const tab = lang === "rust" && /\b(?:fn main|pub fn \w+)\s*\(/.test(source) ? preview?.(source) : undefined;
      const number = ++block;
      const url = tab ? `${root(doc.route)}playground/?from=${doc.route}&block=${number}&tab=${tab}#code=${encodeURIComponent(source)}` : "";
      const body = lang === "rust" ? highlight(source)
        : lang === "python" || lang === "pyi" ? highlight(source, "python") : escape(source);
      return codeBlock(body, "", url, tab ? number : 0);
    })
    .replace(/<table>[\s\S]*?<\/table>/g, table => `<div class="table-wrap" tabindex="0">${table}</div>`);
}

export function listGuides() {
  return `<section class="wrap primary">
    ${intro("Documentation", "New to Goo? " + '<a href="../start/">Get started</a> with the compiler and a first program.')}
    <div class="guide-list">${guides.map(([id, title, summary]) => `<a href="./${id}/">
      ${icon("book", 22)}<div><h2>${title}</h2><p>${summary}</p></div>
    </a>`).join("")}</div>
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
  const toc = `<nav aria-label="On this page" class="contents">
    <div>On this page</div>${sections}
  </nav>`;
  const label = isGuide ? "Docs" : "RFCs";
  return `<div class="wrap reading">
    <article class="prose">
      <div class="crumbs"><a href="../">${label}</a><span>/</span>${proposal ? "RFC " + proposal.number : isGuide ? "Guide" : "Process"}</div>
      <h1>${escape(doc.title)}</h1>${meta}
      <details class="contents-compact"><summary>On this page</summary>${sections}</details>
      ${html}
      <a class="source" href="${file}">${icon("github", 18)} View source on GitHub</a>
      ${adjacent ? `<nav aria-label="Related RFCs" class="adjacent">${adjacent}</nav>` : ""}
    </article>
    <aside>${toc}</aside>
  </div>`;
}
