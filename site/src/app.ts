import { gallery, rfcs } from "./filters.ts";
import { icon } from "./icons.ts";
import { playground } from "./playground.ts";
import { copy, get } from "./ui.ts";

const theme = get("theme");
const html = document.documentElement;

function updateTheme() {
  const label = html.dataset.theme === "dark" ? "Use light theme" : "Use dark theme";
  theme.title = label;
  theme.setAttribute("aria-label", label);
}
updateTheme();
theme.onclick = () => {
  html.dataset.theme = html.dataset.theme === "dark" ? "light" : "dark";
  try {
    localStorage.setItem("goo-theme", html.dataset.theme);
  } catch {}
  updateTheme();
};

const menu = get("menu");
const navigation = get("navigation");
function toggle(open: boolean) {
  menu.setAttribute("aria-expanded", String(open));
  menu.innerHTML = icon(open ? "close" : "menu");
  navigation.classList.toggle("open", open);
}
menu.onclick = event => {
  const open = !navigation.classList.contains("open");
  toggle(open);
  if (open && !event.detail) navigation.querySelector("a")!.focus();
};
document.addEventListener("keydown", event => {
  if (event.key === "Escape" && navigation.classList.contains("open")) {
    toggle(false);
    menu.focus();
  }
});
document.addEventListener("click", event => {
  const el = event.target as Element;
  // Toggling replaces the icon, so the original target may be detached.
  if (navigation.classList.contains("open") && !event.composedPath().includes(menu)) toggle(false);
  const button = el.closest<HTMLElement>("[data-copy]");
  if (button) void copy(button, button.parentElement!.querySelector("code")!.textContent!);
});

if (get("gallery")) gallery();
if (get("proposals")) rfcs();
if (get("source")) playground();

// The long guides contain many code blocks. Keep the ones that need
// horizontal scrolling reachable by keyboard without extra tab stops.
if ("ResizeObserver" in window) {
  const scrollables = new ResizeObserver(entries => {
    for (const { target } of entries) {
      if (target.scrollWidth > target.clientWidth) target.setAttribute("tabindex", "0");
      else target.removeAttribute("tabindex");
    }
  });
  for (const region of document.querySelectorAll(".prose .code-block pre, .table-wrap")) {
    scrollables.observe(region);
  }
}

const contents = document.querySelector<HTMLElement>(".contents");
if (contents) {
  const heads = [...document.querySelectorAll<HTMLElement>("article h2[id]")];
  const links = [...contents.querySelectorAll<HTMLElement>("a")];
  let current = -1;
  function mark() {
    const index = heads.findLastIndex(head => head.getBoundingClientRect().top <= 100);
    if (index === current) return;
    links[current]?.removeAttribute("aria-current");
    current = index;
    const link = links[index];
    if (link) {
      link.setAttribute("aria-current", "location");
      const bounds = link.getBoundingClientRect();
      const parent = link.parentElement!.getBoundingClientRect();
      if (bounds.top < parent.top || bounds.bottom > parent.bottom) {
        contents!.scrollTop += bounds.top - parent.top - parent.height / 2;
      }
    }
  }
  mark();
  window.addEventListener("scroll", mark, { passive: true });
}
