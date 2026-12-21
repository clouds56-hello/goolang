import type { Artifacts } from "./compiler.ts";
import { escape } from "./syntax.ts";

function value(data: unknown): string {
  return typeof data === "string" ? data : JSON.stringify(data);
}

function operation(op: unknown) {
  if (typeof op !== "object" || !op) return value(op);
  const [name, args] = Object.entries(op)[0];
  if (name === "Scalar" && args && typeof args === "object") {
    if ("Float" in args) return "Scalar Float " + args.Float;
    if ("Complex" in args) return "Scalar Complex " + args.Complex.join(", ");
  }
  const operands = Array.isArray(args) ? args.map(arg => JSON.stringify(arg)).join(", ") : JSON.stringify(args);
  return name + " " + operands;
}

function block(items: unknown[], indent: string): string {
  return items.map(item => {
    if (!item || typeof item !== "object") return indent + value(item);
    const [name, args] = Object.entries(item)[0];
    const nested = (code: unknown[]) => " {\n" + block(code, indent + "  ") + "\n" + indent + "}";
    switch (name) {
      case "Set":
        return indent + `v${args[0]} = ${operation(args[1])}`;
      case "If":
        return indent + `If v${args[0]}` + nested(args[1]) + (args[2].length ? " Else" + nested(args[2]) : "");
      case "Loop":
        return indent + "Loop" + nested(args);
      case "With":
        return indent + `With v${args[0]}` + (args[1] === null ? "" : " as v" + args[1]) + nested(args[2]);
      case "Finally":
        return indent + "Try" + nested(args[0]) + " Finally" + nested(args[1]);
      case "TryPython":
        return indent + "TryPython" + nested(args.body) + ` Catch v${args.error}` + nested(args.handler);
      default:
        return indent + operation(item);
    }
  }).join("\n");
}

export function instructions(ir: Artifacts["ir"], index: number) {
  const fn = ir.functions[index];
  const contract = ir.type_requirements?.find(item => item.function === index);
  const signature = contract?.signature ?? `fn ${fn.name}(${fn.params.map(value).join(", ")}) -> ${value(fn.result)}`;
  return `${signature}
  // ${fn.locals} locals
${block(fn.body, "  ")}`;
}

export function bytecode(source: string) {
  return escape(source).replace(/^(\s*\d+)( +)([A-Z0-9_]+)/gm,
    '<span class="syn-comment">$1</span>$2<span class="syn-call">$3</span>');
}
