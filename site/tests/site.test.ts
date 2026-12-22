import { expect, test } from "bun:test";
import { resolve } from "node:path";
import { examples } from "../src/examples.ts";
import { documents, proposals } from "../src/library.ts";
import { highlight } from "../src/syntax.ts";

const dist = resolve(import.meta.dir, "../dist");
const files = new Set(new Bun.Glob("**/*").scanSync({ cwd: dist, onlyFiles: true, dot: true }));
const pages = [...files].filter(file => file.endsWith("index.html"));

test("the site includes each guide, RFC and example from the checkout", async () => {
  expect(files.has(".nojekyll")).toBeTrue();
  expect(pages.length).toBe(7 + documents.length + proposals.length);
  expect(Bun.file(resolve(dist, "assets/compiler.wasm")).size).toBeGreaterThan(0);
  const list = await Bun.file(resolve(dist, "rfcs/index.html")).text();
  for (const item of proposals) {
    expect(files.has(item.route + "index.html")).toBeTrue();
    expect(list).toContain('href="../' + item.route + '"');
  }
  const gallery = await Bun.file(resolve(dist, "examples/index.html")).text();
  for (const [id] of examples) expect(gallery).toContain('href="../playground/?example=' + id + '"');
});

test("the standalone playground includes typed expressions in its initial HTML", async () => {
  const playground = await Bun.file(resolve(dist, "playground/index.html")).text();
  expect(playground).toMatch(/id="tab-hir"[^>]*aria-selected="true"/);
  expect(playground).toMatch(/<pre id="result-text"><button class="hir-source"/);
  const home = await Bun.file(resolve(dist, "index.html")).text();
  expect(home).toMatch(/id="tab-output"[^>]*aria-selected="true"/);
  expect(home).toContain('<pre id="result-text">Sum of squares: 55');
});

test("all local links, resources, guide references and fragments resolve under a project prefix", async () => {
  const prefix = "https://example.invalid/projects/goo/";
  const ids = new Map<string, Set<string>>();
  const links: [string, string][] = [];
  const errors: string[] = [];
  let programs = 0;
  for (const file of pages) {
    const tags = new Set<string>();
    ids.set(file, tags);
    const checker = new HTMLRewriter().on("*", {
      element(element) {
        const id = element.getAttribute("id");
        if (id && tags.has(id)) errors.push(file + " duplicate #" + id);
        if (id) tags.add(id);
        for (const attr of ["href", "src", "srcset"]) {
          const path = element.getAttribute(attr);
          if (!path) continue;
          if (/^https?:/.test(path) && element.tagName === "a") continue;
          links.push([file, path]);
        }
      },
    });
    checker.transform(await Bun.file(resolve(dist, file)).text());
  }
  for (const [, , , , guide] of examples) links.push(["playground/index.html", "../docs/" + guide]);
  for (const [file, path] of links) {
    const url = new URL(path.replaceAll("&amp;", "&").replaceAll("&#39;", "'"), prefix + file);
    const relative = url.pathname.slice(new URL(prefix).pathname.length);
    const key = relative + (url.pathname.endsWith("/") ? "index.html" : "");
    if (key === "playground/index.html" && url.hash.startsWith("#code=")) {
      const snippet = new URLSearchParams(url.hash.slice(1)).get("code")!;
      expect(url.searchParams.get("from") + "index.html").toBe(file);
      expect(ids.get(file)!.has("program-" + url.searchParams.get("block"))).toBeTrue();
      expect(["output", "bytecode"]).toContain(url.searchParams.get("tab") ?? "");
      expect(snippet).toContain("fn ");
      expect(new TextEncoder().encode(snippet).length).toBeLessThanOrEqual(32768);
      programs++;
      url.hash = "";
    }
    if (!url.href.startsWith(prefix) || !files.has(key) ||
      (url.hash && !ids.get(key)?.has(decodeURIComponent(url.hash.substring(1))))) {
      errors.push(file + " -> " + path);
    }
  }
  expect(links.length).toBeGreaterThan(pages.length * 10);
  expect(programs).toBeGreaterThan(0);
  expect([...new Set(errors)]).toEqual([]);
});

test("highlighted code and interpolation cannot become markup", () => {
  const code = 'fn main() { println(f"<img onerror=alert(42)> {name}"); } // </span>';
  const markup = highlight(code);
  expect(markup).toContain("&lt;img");
  expect(markup).not.toContain("<img");
  expect(markup).toContain("&lt;/span&gt;");
  expect(markup).toContain('<span class="syn-num">{name}</span>');
});

test("Goo macro calls and Python comments use different highlighting", () => {
  const code = "#debug(42) + 1";
  expect(highlight(code)).toContain('<span class="syn-call">#debug</span>');
  expect(highlight(code)).toContain('<span class="syn-num">42</span>');
  expect(highlight("#[trace]")).not.toContain("syn-comment");
  expect(highlight(code, "python")).toBe('<span class="syn-comment">#debug(42) + 1</span>');
});

test("nullable syntax highlights safe access and propagation separately", () => {
  const code = highlight("fn label(u: User?) -> str? { u?.name! }");
  for (const op of ["?", "?.", "!"]) {
    expect(code).toContain(`<span class="syn-op">${op}</span>`);
  }
});
