import { join, normalize } from "node:path";

/**
 * Serves `dir` (a static Storybook) on a free port of 127.0.0.1, for the checks that drive it in Chromium. `headers`
 * names the response headers of a path, as overlordd sets them on the real app (the lens frame's CSP).
 */
export function serveStorybook(
  dir: string,
  headers: (path: string) => Readonly<Record<string, string>> = () => ({}),
) {
  return Bun.serve({
    fetch: (request) => {
      const path = normalize(decodeURIComponent(new URL(request.url).pathname)).replace(
        /^\/+/u,
        "",
      );
      if (path.startsWith("..")) {
        return new Response("outside the build", { status: 403 });
      }
      const file = Bun.file(join(dir, path === "" ? "index.html" : path));
      const extra = headers(`/${path}`);
      // A story's live calls (the change stream) are not in the build: a 404, as overlordd unreachable answers them.
      return file.size === 0
        ? new Response("not in the build", { status: 404 })
        : new Response(file, { headers: extra });
    },
    hostname: "127.0.0.1",
    port: 0,
  });
}
