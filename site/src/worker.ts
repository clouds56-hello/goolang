import { compiler, run, type Request, type Response } from "./compiler.ts";

let compile: ReturnType<typeof compiler> | undefined;

async function load() {
  const response = await fetch(new URL("compiler.wasm", self.location.href));
  if (!response.ok) throw new Error("Could not load the Goo compiler. Check your connection and try again.");
  const module = response.headers.get("content-type") === "application/wasm"
    ? await WebAssembly.compileStreaming(response)
    : await WebAssembly.compile(await response.arrayBuffer());
  return compiler(module);
}

self.onmessage = async ({ data: request }: MessageEvent<Request>) => {
  try {
    compile ??= await load();
    self.postMessage({ ready: true });
    const compilation = compile(request.source, request.minor, request.target);
    const response: Response = { compilation };
    if (!("error" in compilation) && request.execute && !compilation.tile_plans) {
      try {
        response.output = await run(compilation);
      } catch (error) {
        response.runtimeError = error instanceof Error ? error.message : String(error);
      }
    }
    self.postMessage(response);
  } catch (error) {
    // Discard a trapped compiler instance before taking another request.
    compile = undefined;
    const detail = error instanceof WebAssembly.RuntimeError
      ? "Compilation stopped at a browser resource limit. Try a smaller program."
      : error instanceof Error ? error.message : String(error);
    self.postMessage({ compilation: { error: detail } });
  }
};
