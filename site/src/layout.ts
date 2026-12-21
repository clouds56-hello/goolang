import { action, icon } from "./icons.ts";
import { escape } from "./syntax.ts";

export const repo = "https://github.com/clouds56-hello/goolang";
export function root(route: string) {
  return "../".repeat(route.split("/").filter(Boolean).length) || "./";
}

const navigation = [
  ["Features", "#features"],
  ["Examples", "examples/"],
  ["Playground", "playground/"],
  ["RFCs", "rfcs/"],
  ["Docs", "docs/"],
];

export function page(route: string, title: string, description: string, body: string) {
  const base = root(route);
  const asset = base + "assets/";
  const brand = `<a class="brand" href="${base}" aria-label="Goo home">
    <img src="${asset}goo.png" width="40" height="30" alt="">Goo
  </a>`;
  const fullTitle = !route ? "Goo programming language" : title + " · Goo";
  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <meta name="description" content="${escape(description)}">
  <meta name="color-scheme" content="light dark">
  <meta property="og:title" content="${escape(fullTitle)}">
  <meta property="og:description" content="${escape(description)}">
  <meta property="og:type" content="website">
  <link rel="icon" type="image/png" href="${asset}goo.png">
  <link rel="stylesheet" href="${asset}style.css">
  <title>${escape(fullTitle)}</title>
  <script>
    try {
      document.documentElement.dataset.theme = localStorage.getItem("goo-theme") ||
        (matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
    } catch {}
  </script>
  <script type="module" src="${asset}app.js"></script>
</head>
<body data-root="${base}">
  <a class="skip" href="#main">Skip to content</a>
  <header class="masthead">
    <div class="wrap nav-wrap">
      ${brand}
      <nav aria-label="Main" id="navigation">${navigation.map(([name, path]) =>
        `<a href="${base + path}"${route.startsWith(path) ? ' aria-current="page"' : ""}>${name}</a>`
      ).join("")}</nav>
      <div class="nav-tools">
        <a class="github" href="${repo}" aria-label="Goo on GitHub">${icon("github", 21)}<span>GitHub</span></a>
        <button class="icon-button" id="theme" aria-label="Toggle color theme" title="Toggle color theme">
          ${icon("moon", 21)}${icon("sun", 21)}
        </button>
        ${action("menu", "Menu", 'id="menu" aria-controls="navigation" aria-expanded="false"')}
      </div>
    </div>
  </header>
  <main id="main">${body}</main>
  <footer>
    <div class="wrap footer-wrap">
      ${brand}
      <nav aria-label="Footer">
        <a href="${base}start/">Get started</a>
        <a href="${base}docs/roadmap/">Roadmap</a>
        <a href="${base}rfcs/">RFCs</a>
        <a href="${repo}">GitHub</a>
      </nav>
    </div>
  </footer>
  <div id="notice" role="status"></div>
</body>
</html>`;
}

export function intro(title: string, summary: string) {
  return `<div class="intro"><h1>${escape(title)}</h1><p>${summary}</p></div>`;
}

export function codeBlock(html: string, label = "", playground = "", number = 0) {
  return `<div class="code-block"${number ? ` id="program-${number}"` : ""}>${label ? `<div class="block-label">${escape(label)}</div>` : ""}
    ${action("copy", "Copy code", "data-copy")}
    <pre tabindex="0"><code>${html}</code></pre>
    ${playground ? `<a class="try" href="${escape(playground)}">${icon("terminal", 17)} Open in playground</a>` : ""}
  </div>`;
}
