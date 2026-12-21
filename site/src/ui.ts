import { icon } from "./icons.ts";

export function get<T extends HTMLElement = HTMLElement>(id: string) {
  return document.getElementById(id) as T;
}

let noticeTimer = 0;
export function notice(message: string) {
  const box = get("notice");
  box.textContent = message;
  clearTimeout(noticeTimer);
  noticeTimer = window.setTimeout(() => { box.textContent = ""; }, 2600);
}

const copying = new WeakSet<HTMLElement>();
export async function copy(button: HTMLElement, content: string, success = "Copied") {
  if (copying.has(button)) return;
  try {
    await navigator.clipboard.writeText(content);
    notice(success);
    copying.add(button);
    const previous = button.innerHTML;
    button.innerHTML = icon("check", 18);
    window.setTimeout(() => {
      copying.delete(button);
      button.innerHTML = previous;
    }, 1400);
  } catch {
    notice("Clipboard unavailable. Select and copy the text manually.");
  }
}
