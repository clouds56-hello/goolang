import { get } from "./ui.ts";

function match(query: string) {
  const parts = query.toLowerCase().trim().replace(/^#/, "").split(/\s+/);
  return (text: string) => parts.every(part => text.includes(part));
}

function update(params: Record<string, string>, push = false) {
  const url = new URL(location.href);
  for (const [key, value] of Object.entries(params)) {
    if (value) url.searchParams.set(key, value);
    else url.searchParams.delete(key);
  }
  if (url.href !== location.href) {
    if (push) history.pushState(null, "", url);
    else history.replaceState(null, "", url);
  }
}

export function gallery() {
  const query = get<HTMLInputElement>("query");
  const buttons = [...document.querySelectorAll<HTMLButtonElement>(".group-filters button")];
  const items = [...document.querySelectorAll<HTMLElement>("#gallery article")];
  let group = "All";
  function filter() {
    const matches = match(query.value);
    let count = 0;
    for (const button of buttons) button.setAttribute("aria-pressed", String(group === button.textContent));
    for (const row of items) {
      row.hidden = (group !== "All" && group !== row.dataset.group) || !matches(row.textContent!.toLowerCase());
      if (!row.hidden) count++;
    }
    get("none").hidden = count > 0;
    update({ q: query.value, group: group === "All" ? "" : group });
  }
  const initial = new URLSearchParams(location.search);
  query.value = initial.get("q") ?? "";
  group = buttons.find(b => b.textContent === initial.get("group"))?.textContent || "All";
  buttons.forEach(button => button.onclick = () => {
    group = button.textContent!;
    filter();
  });
  query.oninput = filter;
  get("none").querySelector("button")!.onclick = () => {
    query.value = "";
    group = "All";
    filter();
    query.focus();
  };
  filter();
}

export function rfcs() {
  const query = get<HTMLInputElement>("query");
  const status = get<HTMLSelectElement>("status");
  const order = get<HTMLSelectElement>("order");
  const list = get("proposals");
  const rows = [...list.querySelectorAll<HTMLElement>(".proposal")].map(row => ({
    row,
    number: row.querySelector(".mono")!.textContent!,
    search: ("rfc " + row.textContent + " " + row.dataset.search).replace(/\s+/g, " ").toLowerCase(),
  }));
  const limit = 24;
  function filter(requested = 1, push = false) {
    const matches = match(query.value);
    const number = query.value.trim().match(/^(?:rfc\s*)?#?(\d{1,4})$/i)?.[1].padStart(4, "0");
    const items = rows.filter(({ row, search, number: id }) =>
      (!status.value || row.dataset.status === status.value) && (number ? id === number : matches(search))
    );
    if (order.value) items.reverse();
    const count = items.length;
    const pages = Math.max(1, Math.ceil(count / limit));
    const page = Math.max(1, Math.min(pages, requested || 1));
    const first = (page - 1) * limit;
    get("count").textContent = `${count} RFC${count === 1 ? "" : "s"}`;
    get("none").hidden = count > 0;
    list.replaceChildren(...items.slice(first, first + limit).map(item => item.row));
    update({ q: query.value, status: status.value, order: order.value, page: page > 1 ? String(page) : "" }, push);
    const nav = get("pagination");
    nav.replaceChildren();
    if (pages < 2) return;
    function add(label: string, target: number) {
      const button = document.createElement("button");
      button.textContent = label;
      button.disabled = target < 1 || target > pages;
      if (target === page) button.setAttribute("aria-current", "page");
      button.onclick = () => {
        if (target === page) return;
        filter(target, true);
        const heading = get("count");
        heading.tabIndex = -1;
        heading.focus({ preventScroll: true });
        heading.scrollIntoView({ block: "start" });
      };
      nav.append(button);
    }
    add("Previous", page - 1);
    const firstPage = Math.max(1, Math.min(page - 1, pages - 2));
    for (let i = firstPage; i <= Math.min(firstPage + 2, pages); i++) add(String(i), i);
    add("Next", page + 1);
  }
  function restore() {
    const params = new URLSearchParams(location.search);
    query.value = params.get("q") ?? "";
    status.value = params.get("status") ?? "";
    order.value = params.get("order") ?? "";
    if (!status.value) status.selectedIndex = 0;
    if (!order.value) order.selectedIndex = 0;
    filter(parseInt(params.get("page") || "1", 10));
  }
  query.oninput = status.onchange = order.onchange = () => filter();
  get("none").querySelector("button")!.onclick = () => {
    query.value = status.value = order.value = "";
    filter();
    query.focus();
  };
  window.addEventListener("popstate", restore);
  restore();
}
