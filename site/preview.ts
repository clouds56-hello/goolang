import { resolve, sep } from "node:path";

const directory = resolve(import.meta.dir, "dist");
const prefix = "/goolang/";

export function preview(port = 0) {
  return Bun.serve({
    hostname: "127.0.0.1",
    port,
    async fetch(request) {
      if (request.method !== "GET" && request.method !== "HEAD") {
        return new Response("Method not allowed", { status: 405 });
      }
      const url = new URL(request.url);
      if (url.pathname === "/" || url.pathname === prefix.slice(0, -1)) {
        return Response.redirect(prefix + url.search, 302);
      }
      const missing = () => new Response("Page not found", { status: 404 });
      if (!url.pathname.startsWith(prefix)) return missing();
      let path: string;
      try {
        path = decodeURIComponent(url.pathname.slice(prefix.length));
      } catch {
        return missing();
      }
      if (path.includes("\0")) return missing();
      const filename = resolve(directory, path);
      if (filename !== directory && !filename.startsWith(directory + sep)) return missing();
      const file = Bun.file(url.pathname.endsWith("/") ? resolve(filename, "index.html") : filename);
      if (!await file.exists()) {
        if (await Bun.file(resolve(filename, "index.html")).exists()) {
          return Response.redirect(url.pathname + "/" + url.search, 301);
        }
        return missing();
      }
      return new Response(file, { headers: { "Cache-Control": "no-store" } });
    },
  });
}

if (import.meta.main) {
  const server = preview(Number(process.env.PORT ?? "4173"));
  console.log(`Local preview at ${new URL(prefix, server.url)}`);
}
