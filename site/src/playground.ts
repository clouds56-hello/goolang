import { decode, type Artifacts, type Request, type Response } from "./compiler.ts";
import { defaultTab, type Example } from "./examples.ts";
import { icon } from "./icons.ts";
import { bytecode, entryDeclaration, instructions, symbolMarkup, treeMarkup, typedTree, type TypedRow } from "./listing.ts";
import { escape, highlight, lineNumbers } from "./syntax.ts";
import { copy, get, notice } from "./ui.ts";

const tabs = ["output", "plan", "hir", "mir", "ir", "bytecode"] as const;
type Tab = typeof tabs[number];

function planSummary(body: string) {
  const { selected, framework, implementation, const_parameters } = JSON.parse(body);
  const parts = [selected === "default" ? "Default" : selected.toUpperCase() + " override"];
  if (implementation.candidates?.length) {
    parts.push((implementation.candidates.length + 1) + " candidates");
  } else {
    if (framework === "cuda") parts.push((implementation.threads ?? 128) + " threads");
    for (const key of const_parameters) parts.push(key + " " + implementation.constants[key]);
  }
  return parts.join(" · ");
}

// Keep the source spelling in the picker. Avoid path punctuation in downloads.
function planFile(key: string) {
  const [name, sizes] = key.split("::<");
  const suffix = sizes?.slice(0, -1).split(", ").map(size => size === "_" ? "auto" : size);
  return [name.replaceAll("::", "_"), ...(suffix ?? [])].join("_") + ".plan.json";
}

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
  const kernel = get<HTMLSelectElement>("kernel");
  const target = get<HTMLSelectElement>("target");
  const schedule = get("schedule");
  const tileSwitch = get<HTMLButtonElement>("tile-switch");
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
  let selectedKernel = params.get("kernel") ?? selected.kernel;
  let preferKernel = params.has("kernel");
  let rawPlan = params.get("plan") === "json";
  const device = params.get("target");
  if (device && [...target.options].some(option => option.value === device)) target.value = device;
  let active: Tab = "output";
  let output: string | null = null;
  let runtimeError = "";
  let failure = "";
  let artifacts: Artifacts | undefined;
  let tree: Artifacts["hir"] | undefined;
  let declaration: number | undefined;
  let linked: number | undefined;
  const formats = { hir: "steps", mir: "steps", ir: "steps" };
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
    if (active !== defaultTab(selected)) url.searchParams.set("tab", active);
    if (version.value !== "14") url.searchParams.set("python", version.value);
    if (active === "plan" || focusedPlan()) {
      if (target.value !== "cuda") url.searchParams.set("target", target.value);
      if (selectedKernel && (selectedKernel !== selected.kernel || selected.focus)) url.searchParams.set("kernel", selectedKernel);
      if (active === "plan" && rawPlan) url.searchParams.set("plan", "json");
    }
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

  function focusedPlan() {
    const tile = artifacts?.tile_plans?.[kernel.value];
    if (!tile || active === "plan") return tile;
    if (active === "hir") {
      const fn = declaration === undefined ? undefined : tree?.functions[declaration];
      return fn?.body.kind === "TileKernel" && fn.name === JSON.parse(tile.json).name ? tile : undefined;
    }
    return tile.host === linked ? tile : undefined;
  }

  function chooseFunction(index: number) {
    if (!tree) return;
    const functions = tree.functions;
    if (active === "hir") {
      declaration = index;
      linked = functions[index].linked_function ?? undefined;
    } else {
      linked = index;
      const match = functions.findIndex(fn => fn.linked_function === index);
      declaration = match < 0 ? undefined : match;
    }
    const plans = artifacts?.tile_plans;
    if (plans) {
      const key = active === "hir" ? functions[index].name
        : Object.keys(plans).find(name => plans[name].host === index);
      if (key && Object.hasOwn(plans, key)) {
        kernel.value = key;
        selectKernel();
      }
      syncUrl();
    }
  }

  // A source declaration can be dropped, and a generated helper has no
  // source declaration. Never use an index from one list in the other.
  function rebuildFunctionOptions() {
    if (!tree) return;
    const typed = active === "hir";
    const bodies = artifacts?.ir.functions.slice(0, active === "mir" ? artifacts.mir.length : undefined) ?? [];
    const count = new Map<string, number>();
    for (const fn of tree.functions) count.set(fn.name, (count.get(fn.name) ?? 0) + 1);
    const options = typed
      ? tree.functions.map((fn, index) => ({ fn, index }))
        .sort((a, b) => a.fn.span.file - b.fn.span.file || a.fn.span.start - b.fn.span.start)
        .map(({ fn, index }) => new Option(count.get(fn.name)! > 1 ? fn.signature : fn.name, String(index)))
      : bodies.map((fn, index) => new Option(fn.name, String(index)));
    const index = typed ? declaration : linked !== undefined && linked < bodies.length ? linked : undefined;
    if (index === undefined && options.length) {
      const missing = new Option(typed ? "Generated function" : linked !== undefined ? "Backend function" : "No linked body", "");
      missing.disabled = true;
      options.unshift(missing);
    }
    const plans = artifacts?.tile_plans;
    if (plans) {
      const keys = new Map(Object.entries(plans).map(([key, tile]) => [tile.host, key]));
      const groups = ["Kernels", "Host functions", "Runtime"].map(label => {
        const group = document.createElement("optgroup");
        group.label = label;
        return group;
      });
      for (const option of options) {
        const id = Number(option.value);
        const key = !option.value ? undefined : typed
          ? tree.functions[id].body.kind === "TileKernel" && tree.functions[id].name : keys.get(id);
        if (key) option.text = key;
        groups[key ? 0 : option.text.startsWith("@std::") ? 2 : 1].append(option);
      }
      func.replaceChildren(...groups.filter(group => group.childElementCount));
    } else func.replaceChildren(...options);
    func.value = index === undefined ? "" : String(index);
  }

  text.onclick = event => {
    const symbol = (event.target as Element).closest<HTMLButtonElement>("[data-symbol]")?.dataset.symbol;
    if (symbol) {
      for (const token of text.querySelectorAll<HTMLButtonElement>("[data-symbol]")) {
        const selected = token.dataset.symbol === symbol;
        token.classList.toggle("marked", selected);
        if (selected && token.hasAttribute("data-definition")) {
          token.focus({ preventScroll: true });
          token.scrollIntoView({ block: "nearest", inline: "nearest" });
        }
      }
      return;
    }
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
    const host = (selected.python || selected.local) && !edited;
    const plan = active === "plan";
    const hasPlans = !!artifacts?.tile_plans || (!edited && !!selected.kernel);
    const tile = focusedPlan();
    const inspect = host || active !== "output";
    const hir = active === "hir";
    const hasFunctions = (hir ? tree : artifacts) && func.options.length > 0;
    const chosen = Number(func.value);
    const mir = active === "mir";
    const listing = active === "ir" || hir || mir;
    const raw = listing && (format.value === "json" || !hasFunctions);
    const assembly = active === "bytecode";
    const label = busy ? "Stop" : inspect ? "Compile" : "Run";
    run.innerHTML = icon(busy ? "stop" : "run", 17) + label;
    run.title = label + " (Ctrl or ⌘ + Enter)";
    run.classList.toggle("stop", busy);
    get("inspector").hidden = active === "output";
    get("tab-plan").hidden = !plan && !hasPlans;
    get("tab-output").hidden = active !== "output" && (plan || hasPlans);
    func.parentElement!.hidden = plan || !hasFunctions || raw;
    kernel.parentElement!.hidden = !plan || !kernel.options.length;
    target.parentElement!.hidden = !plan;
    schedule.hidden = !tile || busy || !!failure || raw;
    if (tile && !schedule.hidden) {
      get("schedule-label").textContent = plan ? planSummary(tile.json)
        : hir ? "Kernel source · " + planSummary(tile.json) : "Generated host launcher";
      tileSwitch.textContent = plan ? (rawPlan ? "Kernel IR" : "Raw JSON") : "View kernel";
    }
    if (listing) {
      format.options[0].text = hir ? (tile ? "Kernel tree" : "Typed tree")
        : mir ? (tile ? "Host blocks" : "Basic blocks") : (tile ? "Host IR" : "Instructions");
    }
    version.parentElement!.hidden = !assembly;
    format.parentElement!.hidden = !listing;
    result.setAttribute("aria-busy", String(busy));
    result.dataset.tab = active;
    const localBuild = assembly && selected.local && !edited && artifacts && !artifacts.pyc;
    const error = failure || (assembly && !localBuild ? artifacts?.python_error
      : active === "output" ? runtimeError : "");
    let body: string;
    let rows: TypedRow[] | undefined;
    let info = false;
    if (busy) body = loading;
    else if (error) body = error;
    else if (localBuild) {
      info = true;
      body = "Build this module with the Goo CLI to create its companion libraries. You can inspect the tile plan, HIR, MIR and IR here.";
    } else if (plan && tile) body = rawPlan ? tile.json : tile.listing;
    else if (active === "output" && output !== null) body = output || "Program finished without output.";
    else if (tree && hir && raw) body = JSON.stringify(tree, null, 2);
    else if (tree && active !== "output" && hasFunctions && !func.value && !raw) {
      info = true;
      body = hir ? "This function was generated during lowering."
        : mir && linked !== undefined ? "This function was generated after MIR lowering."
        : "This declaration was removed during linking.";
    } else if (tree && hir) {
      rows = typedTree(tree, chosen, tile && JSON.parse(tile.json).selected);
      body = rows.map(row => row.text).join("\n");
    } else if (artifacts && mir) body = raw ? artifacts.mir_json : artifacts.mir[chosen];
    else if (artifacts && active === "ir") body = raw ? artifacts.ir_json : instructions(artifacts.ir, chosen);
    else if (artifacts && assembly) body = artifacts.bytecode[chosen]?.body ?? "No functions to display.";
    else {
      info = true;
      body = host && active === "output"
        ? "Run this module locally. Inspect its types in HIR or its instructions in Bytecode."
        : active === "output" ? "Press Run to see output." : "Press Compile to inspect your code.";
    }
    text.className = busy || info ? "hint" : error ? "diagnostic" : "";
    const showCode = !error && !busy && !info && body.length <= 100_000;
    if (showCode && assembly) text.innerHTML = bytecode(body);
    else if (showCode && rows) text.innerHTML = treeMarkup(rows);
    else if (showCode && mir && !raw) text.innerHTML = symbolMarkup(body);
    else if (showCode && plan && !rawPlan) {
      text.className = "kernel-ir";
      text.innerHTML = symbolMarkup(body, "tile");
    } else if (showCode && (listing || plan)) text.innerHTML = highlight(body);
    else text.textContent = body;
    get("prompt").hidden = !!error || active !== "output";
    result.scrollTo(0, 0);
    get("copy-result").hidden = busy || info || !body;
    if (save) {
      get("editor-hint").textContent = showCode && rows && text.querySelector(".hir-source")
        ? "Select a row to highlight its source."
        : showCode && mir && !raw ? "Select a value or block to find its definition."
        : showCode && plan && !rawPlan && text.querySelector("[data-symbol]") ? "Select a value to find its definition in the kernel."
        : plan ? "Preview only. Download the selected plan as JSON."
        : "Compiles in this tab. Your code stays here.";
      get("shortcut-action").textContent = "to " + label.toLowerCase();
      const extension = plan ? "plan.json" : hir ? "hir.json" : mir ? "mir.json" : active === "ir" ? "json" : assembly ? "pyc" : "wasm";
      const available = plan ? tile : listing ? (hir ? tree : artifacts) : assembly ? artifacts?.pyc : artifacts?.wasm;
      save.hidden = busy || !!failure || !available;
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
      tree = data.hir;
      const names = Object.keys(data.tile_plans ?? {});
      kernel.replaceChildren(...names.map(name => new Option(name, name)));
      const preferred = [selectedKernel, selectedKernel?.split("::<")[0], selected.kernel];
      selectedKernel = preferred.find(name => name && names.includes(name)) ?? names[0];
      if (selectedKernel) kernel.value = selectedKernel;
      const initialSelection = declaration === undefined && linked === undefined;
      if (selectedKernel && (active === "plan" || (initialSelection && (edited || preferKernel || !selected.focus)))) {
        selectKernel();
      } else if (initialSelection) {
        const focus = selected.focus ?? selectedKernel;
        const index = tree.functions.findIndex(fn => fn.name === focus && fn.span.file === 0);
        if (tree.functions.length) declaration = index < 0 ? entryDeclaration(data) : index;
        linked = index < 0 ? (data.ir.functions.length ? data.ir.entry ?? 0 : undefined)
          : tree.functions[index].linked_function ?? undefined;
      }
      // Replacing the editor contents can change which view is available.
      // Switching from a plan to portable code never runs the new source.
      if (active === "output" && selectedKernel) {
        status.textContent = "Compilation complete. Showing the tile plan.";
        return activate("plan", false);
      }
      if (active === "plan" && !selectedKernel) {
        status.textContent = "Compilation complete. No tile kernels in this program.";
        return activate(data.wasm && data.ir.entry !== null ? "output" : "hir", false);
      }
      rebuildFunctionOptions();
      // Version changes need the rebuilt host-to-kernel mapping for the URL.
      syncUrl();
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
    const task: Request = { source: source.value, minor: Number(version.value), target: target.value, execute };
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

  function selectKernel() {
    const tile = artifacts?.tile_plans?.[kernel.value];
    if (!tile || !tree) return;
    selectedKernel = kernel.value;
    const name = JSON.parse(tile.json).name;
    const index = tree.functions.findIndex(fn => fn.name === name && fn.body.kind === "TileKernel");
    declaration = index < 0 ? undefined : index;
    linked = tile.host ?? undefined;
    const span = tile.source;
    if (span.file === 0 && document.activeElement !== source) {
      // Keep the kernel attribute and its leading comments in view.
      const bytes = new TextEncoder().encode(source.value);
      const lines = new TextDecoder().decode(bytes.subarray(0, span.start)).split("\n");
      let top = Math.max(0, lines.length - 2);
      while (top > 0 && lines[top - 1].trimStart().startsWith("//")) top--;
      source.scrollTo(0, top * parseFloat(getComputedStyle(source).lineHeight));
      syncScroll();
    }
    syncUrl();
  }

  function activate(tab: Tab, inspect = true) {
    if (tab === "output" && (artifacts?.tile_plans || (!edited && selected.kernel))) tab = "plan";
    active = tab;
    if (active === "plan" && kernel.value) selectKernel();
    if (active === "hir" || active === "mir" || active === "ir") {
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
    if (tab !== "output" && inspect && !(tab === "hir" ? tree : artifacts) && !busy) compile(false);
    else render();
  }

  function invalidate() {
    if (busy) clearWorker();
    artifacts = undefined;
    tree = undefined;
    declaration = linked = undefined;
    output = null;
    failure = runtimeError = "";
    func.replaceChildren();
    kernel.replaceChildren();
  }

  function submit() {
    if (busy) return stopped("Stopped.");
    if ((selected.python || selected.local) && !edited && active === "output") activate(defaultTab(selected), false);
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
    help.hidden = !selected.python && !selected.local;
    help.classList.toggle("shell", !!selected.local);
    let instructions = "";
    let example = "";
    if (selected.local) {
      instructions = escape(selected.local.requires);
      example = escape(selected.local.command);
    } else if (selected.python) {
      const { code, packages } = selected.python;
      const requires = packages ? ` and ${escape(packages)} installed` : "";
      const setup = selected.kernel ? ' See the <a href="../docs/tilelang/#try-it">TileLang setup</a> for the C++ compiler and Python environment.' : "";
      instructions = `Download <code>${selected.id}.pyc</code> from Bytecode. In the same folder, run this with CPython 3.${version.value}${requires}.${setup}`;
      example = highlight(code, "python");
    }
    help.innerHTML = example ? `<p>${instructions}</p>
      <div class="code-block"><button class="icon-button" data-copy title="Copy code" aria-label="Copy code">${icon("copy", 18)}</button>
        <pre tabindex="0"><code>${example}</code></pre></div>` : "";
  }

  function open(example: Example, tab?: Tab, code?: string) {
    invalidate();
    if (selected.id !== example.id) {
      selectedKernel = example.kernel;
      preferKernel = false;
      rawPlan = false;
      target.value = "cuda";
    }
    selected = example;
    sample.value = selected.id;
    source.value = code ?? selected.source;
    source.scrollTo(0, 0);
    syncSource();
    if (!edited) output = example.output;
    if (example.preview && code === undefined) {
      tree = example.preview.hir;
      declaration = example.preview.declaration;
      linked = tree.functions[declaration].linked_function ?? undefined;
    }
    describe();
    // Shared fragments can contain arbitrary programs. Compiling and
    // running those always requires an explicit visitor action.
    activate(tab ?? defaultTab(example, !!expand), code === undefined && example.id !== "snippet");
  }

  tabs.forEach(name => {
    const button = get("tab-" + name);
    button.onclick = () => activate(name);
    button.onkeydown = event => {
      const visible = tabs.filter(tab => !get("tab-" + tab).hidden);
      let next = visible.indexOf(name);
      if (event.key === "ArrowRight") next++;
      else if (event.key === "ArrowLeft") next--;
      else if (event.key === "Home") next = 0;
      else if (event.key === "End") next = visible.length - 1;
      else return;
      event.preventDefault();
      const tab = visible[(next + visible.length) % visible.length];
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
  sample.onchange = () => open(examplesById.get(sample.value)!, active === "hir" ? "hir" : undefined);
  get("copy").onclick = () => copy(get("copy"), source.value, "Source copied");
  get("copy-result").onclick = () => copy(get("copy-result"), text.textContent!);
  if (!expand) {
    get("share").onclick = () => copy(get("share"), address().href, "Playground link copied");
    save.onclick = () => {
      if (active === "hir" && tree) download(selected.id + ".hir.json", JSON.stringify(tree, null, 2) + "\n");
      if (!artifacts) return;
      if (active === "plan" && artifacts.tile_plans?.[kernel.value]) {
        download(planFile(kernel.value), artifacts.tile_plans[kernel.value].json + "\n");
      }
      if (active === "mir") download(selected.id + ".mir.json", artifacts.mir_json + "\n");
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
    if (active === "hir" || active === "mir" || active === "ir") formats[active] = format.value;
    render();
  };
  tileSwitch.onclick = () => {
    if (active !== "plan") {
      rawPlan = false;
      activate("plan");
      return;
    }
    rawPlan = !rawPlan;
    syncUrl();
    render();
  };
  kernel.onchange = () => {
    selectKernel();
    render();
  };
  target.onchange = version.onchange = () => {
    if (busy) clearWorker();
    artifacts = undefined;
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
      source: custom, summary: "Edit this example and compile it to inspect the results. Portable programs can run in the browser. Python modules and tile kernels run locally.",
      guide: "", group: "", output: null,
    };
    examplesById.set(selected.id, selected);
    sample.add(new Option(selected.file, selected.id), 0);
  }
  open(selected, tabs.find(name => name === params.get("tab")), custom);
}
