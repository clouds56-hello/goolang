import { decode, type Artifacts, type Request, type Response } from "./compiler.ts";
import type { Example } from "./examples.ts";
import { icon } from "./icons.ts";
import { bytecode, instructions, typedTree, type TypedRow } from "./listing.ts";
import { highlight, lineNumbers } from "./syntax.ts";
import { copy, get, notice } from "./ui.ts";

const tabs = ["output", "hir", "ir", "bytecode"] as const;
type Tab = typeof tabs[number];

function download(name: string, body: BlobPart) {
  const a = document.createElement("a");
  a.download = name;
  a.href = URL.createObjectURL(new Blob([body]));
  a.click();
  window.setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

export function playground() {
  const examples: Example[] = JSON.parse(get("examples").textContent!);
  const source = get<HTMLTextAreaElement>("source");
  const sample = get<HTMLSelectElement>("example");
  const version = get<HTMLSelectElement>("version");
  const func = get<HTMLSelectElement>("function");
  const format = get<HTMLSelectElement>("format");
  const expand = get<HTMLAnchorElement>("expand");
  const result = get("result");
  const text = get("result-text");
  const status = get("editor-status");
  const run = get<HTMLButtonElement>("run");
  const save = get<HTMLButtonElement>("download");
  const reset = get<HTMLButtonElement>("reset");
  const examplesById = new Map(examples.map(e => [e.id, e]));
  const initial = new URL(location.href);
  const params = expand ? new URLSearchParams() : initial.searchParams;
  const from = params.get("from") || "";
  const block = Number(params.get("block"));
  const articleAnchor = Number.isSafeInteger(block) && block > 0 ? "#program-" + block : "";
  const fromArticle = /^(?:docs\/[a-z_]+|rfcs\/\d{4})\/$/.test(from);
  let selected = examplesById.get(params.get("example") ?? "") || examples[0];
  let active: Tab = "output";
  let output: string | null = null;
  let runtimeError = "";
  let failure = "";
  let artifacts: Artifacts | undefined;
  let declaration: number | undefined;
  let linked: number | undefined;
  const formats = { hir: "steps", ir: "steps" };
  let worker: Worker | undefined;
  let timer = 0;
  let busy = false;
  let loading = "";
  let edited = false;

  function address() {
    const url = new URL(document.body.dataset.root + "playground/", location.href);
    if (selected.id === "snippet") {
      url.searchParams.set("from", from);
      if (articleAnchor) url.searchParams.set("block", String(block));
    } else {
      url.searchParams.set("example", selected.id);
    }
    if (active !== (selected.python ? "bytecode" : "output")) url.searchParams.set("tab", active);
    if (version.value !== "14") url.searchParams.set("python", version.value);
    if (edited || selected.id === "snippet") url.hash = "code=" + encodeURIComponent(source.value);
    return url;
  }

  function syncUrl() {
    if (expand) expand.href = address().href;
    else if (!edited) history.replaceState(null, "", address());
  }

  function syncScroll() {
    get("lines").scrollTop = source.scrollTop;
    get("colors").scrollTop = source.scrollTop;
    get("colors").scrollLeft = source.scrollLeft;
  }

  function syncSource() {
    edited = selected.source !== source.value;
    if (expand) reset.hidden = !edited;
    else reset.disabled = !edited;
    get("colors").innerHTML = highlight(source.value) + "\n";
    get("lines").textContent = lineNumbers(source.value);
    syncScroll();
    syncUrl();
  }

  function chooseFunction(index: number) {
    if (!artifacts) return;
    const functions = artifacts.hir.functions;
    if (active === "hir") {
      declaration = index;
      linked = functions[index].linked_function ?? undefined;
    } else {
      linked = index;
      const match = functions.findIndex(fn => fn.linked_function === index);
      declaration = match < 0 ? undefined : match;
    }
  }

  // A source declaration can be dropped, and a generated helper has no
  // source declaration. Never use an index from one list in the other.
  function rebuildFunctionOptions() {
    if (!artifacts) return;
    const { hir, ir } = artifacts;
    const typed = active === "hir";
    const count = new Map<string, number>();
    for (const fn of hir.functions) count.set(fn.name, (count.get(fn.name) ?? 0) + 1);
    const options = typed
      ? hir.functions.map((fn, index) => ({ fn, index }))
        .sort((a, b) => a.fn.span.file - b.fn.span.file || a.fn.span.start - b.fn.span.start)
        .map(({ fn, index }) => new Option(count.get(fn.name)! > 1 ? fn.signature : fn.name, String(index)))
      : ir.functions.map((fn, index) => new Option(fn.name, String(index)));
    const index = typed ? declaration : linked;
    if (index === undefined && options.length) {
      const missing = new Option(typed ? "Generated function" : "No linked body", "");
      missing.disabled = true;
      options.unshift(missing);
    }
    func.replaceChildren(...options);
    func.value = index === undefined ? "" : String(index);
  }

  function showTree(rows: TypedRow[]) {
    text.innerHTML = rows.map(({ text, span }) => {
      const line = highlight(text);
      if (!span || span.file !== 0 || span.end <= span.start) return line;
      return `<button class="hir-source" type="button" title="Select source" data-start="${span.start}" data-end="${span.end}">${line}</button>`;
    }).join("\n");
  }

  text.onclick = event => {
    const row = (event.target as Element).closest<HTMLButtonElement>(".hir-source");
    if (!row) return;
    // Goo spans use UTF-8 bytes. Textarea selections use UTF-16 code units.
    const bytes = new TextEncoder().encode(source.value);
    const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
    const position = (offset: string) => decoder.decode(bytes.subarray(0, Number(offset))).length;
    const start = position(row.dataset.start!);
    source.focus({ preventScroll: true });
    source.setSelectionRange(start, position(row.dataset.end!));
    const line = source.value.slice(0, start).split("\n").length - 1;
    source.scrollTop = line * parseFloat(getComputedStyle(source).lineHeight) - source.clientHeight / 2;
    source.scrollIntoView({ block: "nearest" });
    syncScroll();
  };

  function render() {
    const python = selected.python && !edited;
    const inspect = python || active !== "output";
    const hasFunctions = artifacts && func.options.length > 0;
    const chosen = Number(func.value);
    const hir = active === "hir";
    const listing = active === "ir" || hir;
    const raw = listing && (format.value === "json" || !hasFunctions);
    const assembly = active === "bytecode";
    const label = busy ? "Stop" : inspect ? "Compile" : "Run";
    run.innerHTML = icon(busy ? "stop" : "run", 17) + label;
    run.title = label + " (Ctrl or ⌘ + Enter)";
    run.classList.toggle("stop", busy);
    get("inspector").hidden = active === "output";
    func.parentElement!.hidden = !hasFunctions || raw;
    version.parentElement!.hidden = !assembly;
    format.parentElement!.hidden = !listing;
    result.setAttribute("aria-busy", String(busy));
    result.dataset.tab = active;
    const error = failure || (assembly ? artifacts?.python_error : listing ? "" : runtimeError);
    let body: string;
    let rows: TypedRow[] | undefined;
    let info = false;
    if (busy) body = loading;
    else if (error) body = error;
    else if (active === "output" && output !== null) body = output || "Program finished without output.";
    else if (artifacts && hir && raw) body = JSON.stringify(artifacts.hir, null, 2);
    else if (artifacts && active !== "output" && hasFunctions && !func.value && !raw) {
      info = true;
      body = hir ? "This function was generated during lowering." : "This declaration was removed during linking.";
    } else if (artifacts && hir) {
      rows = typedTree(artifacts.hir, chosen);
      body = rows.map(row => row.text).join("\n");
    } else if (artifacts && active === "ir") body = raw ? artifacts.ir_json : instructions(artifacts.ir, chosen);
    else if (artifacts && assembly) body = artifacts.bytecode[chosen]?.body ?? "No functions to display.";
    else {
      info = true;
      body = python && active === "output"
        ? "Run this module in Python. Open the Bytecode tab to inspect it."
        : active === "output" ? "Press Run to see output." : "Press Compile to inspect your code.";
    }
    text.className = busy || info ? "hint" : error ? "diagnostic" : "";
    const showCode = !error && !busy && !info && body.length <= 100_000;
    if (showCode && assembly) text.innerHTML = bytecode(body);
    else if (showCode && rows) showTree(rows);
    else if (showCode && listing) text.innerHTML = highlight(body);
    else text.textContent = body;
    get("prompt").hidden = !!error || active !== "output";
    result.scrollTo(0, 0);
    get("copy-result").hidden = busy || info || !body;
    if (save) {
      const extension = hir ? "hir.json" : active === "ir" ? "json" : assembly ? "pyc" : "wasm";
      save.hidden = busy || !artifacts || !(listing || (assembly ? artifacts.pyc : artifacts.wasm));
      save.title = "Download ." + extension;
      save.setAttribute("aria-label", save.title);
    }
  }

  function clearWorker() {
    clearTimeout(timer);
    busy = false;
    worker?.terminate();
    worker = undefined;
  }

  function stopped(reason: string) {
    clearWorker();
    failure = reason;
    status.textContent = reason;
    render();
  }

  function receive(response: Response) {
    clearTimeout(timer);
    busy = false;
    const data = response.compilation;
    if ("error" in data) {
      failure = data.error;
      status.textContent = "Compilation failed. " + failure;
    } else {
      artifacts = data;
      if (declaration === undefined && linked === undefined) {
        const entry = data.ir.entry ?? 0;
        const original = data.hir.functions.findIndex(fn => fn.linked_function === entry);
        if (data.hir.functions.length) declaration = Math.max(0, original);
        linked = data.ir.functions.length ? entry : undefined;
      }
      rebuildFunctionOptions();
      if (response.output !== undefined) output = response.output;
      if (response.runtimeError) runtimeError = response.runtimeError;
      status.textContent = runtimeError || (response.output !== undefined ? "Run complete. " + output!.slice(0, 180) : "Compilation complete.");
    }
    render();
  }

  function compile(execute: boolean) {
    if (busy) return;
    busy = true;
    failure = runtimeError = "";
    const task: Request = { source: source.value, minor: Number(version.value), execute };
    loading = worker ? "Compiling…" : "Loading the Goo compiler…";
    status.textContent = loading;
    render();
    try {
      worker ??= new Worker(new URL("worker.js", import.meta.url), { type: "module" });
      const current = worker;
      timer = window.setTimeout(() => stopped("Compiler download timed out. Check your connection and try again."), 60000);
      worker.onmessage = (event: MessageEvent<Response | { ready: true }>) => {
        if (worker !== current) return;
        if ("ready" in event.data) {
          clearTimeout(timer);
          timer = window.setTimeout(() => stopped("Time limit reached after 10 seconds. Try a smaller program."), 10000);
          loading = execute ? "Compiling and running…" : "Compiling…";
          render();
        } else receive(event.data);
      };
      worker.onerror = () => {
        if (worker === current) stopped("The compiler worker stopped. Try running the program again.");
      };
      worker.postMessage(task);
    } catch {
      stopped("Could not start the browser compiler. Use a browser that supports WebAssembly and workers.");
    }
  }

  function activate(tab: Tab, inspect = true) {
    active = tab;
    if (active === "hir" || active === "ir") {
      format.options[0].text = active === "hir" ? "Typed tree" : "Instructions";
      format.setAttribute("aria-label", active.toUpperCase() + " format");
      format.value = formats[active];
    }
    rebuildFunctionOptions();
    for (const name of tabs) {
      const button = get("tab-" + name);
      button.setAttribute("aria-selected", String(name === active));
      button.tabIndex = name === active ? 0 : -1;
    }
    result.setAttribute("aria-labelledby", "tab-" + tab);
    syncUrl();
    if (tab !== "output" && inspect && !artifacts && !busy) compile(false);
    else render();
  }

  function invalidate() {
    if (busy) clearWorker();
    artifacts = undefined;
    declaration = linked = undefined;
    output = null;
    failure = runtimeError = "";
    func.replaceChildren();
  }

  function submit() {
    if (busy) return stopped("Stopped.");
    if (selected.python && !edited && active === "output") activate("bytecode", false);
    compile(active === "output");
  }

  function describe() {
    if (expand) return;
    get("sample-title").textContent = selected.title;
    get("sample-description").textContent = selected.summary;
    const link = get<HTMLAnchorElement>("guide");
    const article = selected.id === "snippet";
    link.href = article ? "../" + from + articleAnchor : "../docs/" + selected.guide;
    link.innerHTML = icon("book", 18) + (article ? "Back to the article" : "Read the guide");
    const help = get("python-help");
    help.hidden = !selected.python;
    if (selected.python) {
      help.innerHTML = `<p>Download <code>${selected.id}.pyc</code> from Bytecode. In the same folder, run this with CPython 3.${version.value}${selected.id === "tensors" ? " and PyTorch installed" : ""}.</p>
        <div class="code-block"><button class="icon-button" data-copy title="Copy code" aria-label="Copy code">${icon("copy", 18)}</button>
          <pre tabindex="0"><code>${highlight(selected.python)}</code></pre></div>`;
    }
  }

  function open(example: Example, tab?: Tab, code?: string) {
    invalidate();
    selected = example;
    sample.value = selected.id;
    source.value = code ?? selected.source;
    source.scrollTo(0, 0);
    syncSource();
    if (!edited) output = example.output;
    describe();
    // Shared fragments can contain arbitrary programs. Compiling and
    // running those always requires an explicit visitor action.
    activate(tab || (example.python ? "bytecode" : "output"), !edited && example.id !== "snippet");
  }

  tabs.forEach((name, index) => {
    const button = get("tab-" + name);
    button.onclick = () => activate(name);
    button.onkeydown = event => {
      let next = index;
      if (event.key === "ArrowRight") next++;
      else if (event.key === "ArrowLeft") next--;
      else if (event.key === "Home") next = 0;
      else if (event.key === "End") next = tabs.length - 1;
      else return;
      event.preventDefault();
      const tab = tabs[(next + tabs.length) % tabs.length];
      get("tab-" + tab).focus();
      activate(tab);
    };
  });
  run.onclick = submit;
  reset.onclick = () => open(selected, active);
  source.oninput = () => {
    invalidate();
    syncSource();
    render();
  };
  source.onscroll = syncScroll;
  source.onkeydown = event => {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      submit();
    }
  };
  sample.onchange = () => open(examplesById.get(sample.value)!);
  get("copy").onclick = () => copy(get("copy"), source.value, "Source copied");
  get("copy-result").onclick = () => copy(get("copy-result"), text.textContent!);
  if (!expand) {
    get("share").onclick = () => copy(get("share"), address().href, "Playground link copied");
    save.onclick = () => {
      if (!artifacts) return;
      if (active === "hir") download(selected.id + ".hir.json", JSON.stringify(artifacts.hir, null, 2) + "\n");
      if (active === "ir") download(selected.id + ".json", artifacts.ir_json + "\n");
      if (active === "bytecode" && artifacts.pyc) download(selected.id + ".pyc", decode(artifacts.pyc));
      if (active === "output" && artifacts.wasm) download(selected.id + ".wasm", decode(artifacts.wasm));
    };
  }
  func.onchange = () => {
    chooseFunction(Number(func.value));
    render();
  };
  format.onchange = () => {
    if (active === "hir" || active === "ir") formats[active] = format.value;
    render();
  };
  version.onchange = () => {
    if (busy) clearWorker();
    artifacts = undefined;
    syncUrl();
    describe();
    compile(false);
  };
  const minor = params.get("python");
  if (minor && ["12", "13", "14"].includes(minor)) version.value = minor;
  let custom: string | undefined;
  if (!expand && initial.hash.startsWith("#code=")) {
    const content = new URLSearchParams(initial.hash.slice(1)).get("code")!;
    if (new TextEncoder().encode(content).length <= 32768) custom = content;
    else notice("The shared source exceeds 32 KiB. Showing the original example.");
  }
  if (fromArticle && custom !== undefined) {
    selected = {
      id: "snippet", file: "main.goo", title: from.startsWith("rfcs/") ? "RFC " + from.split("/")[1] + " example" : "Guide example",
      source: custom, summary: "Edit the example here. Run portable programs as WebAssembly or inspect their HIR, IR and CPython bytecode.",
      guide: "", group: "", output: null,
    };
    examplesById.set(selected.id, selected);
    sample.add(new Option(selected.file, selected.id), 0);
  }
  open(selected, tabs.find(name => name === params.get("tab")), custom);
}
