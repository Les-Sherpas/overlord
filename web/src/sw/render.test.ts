import { describe, expect, it } from "vitest";
import {
  type BundleFile,
  CACHE_PREFIX,
  precacheOf,
  renderWorker,
  SW_ACTIVATED,
  stampIndex,
} from "./render";
import template from "./worker.js?raw";

/** A chunk importing `imports` statically and `lazy` dynamically. */
const chunk = (
  fileName: string,
  {
    entry = false,
    imports = [],
    lazy = [],
  }: { entry?: boolean; imports?: string[]; lazy?: string[] } = {},
): BundleFile => ({ dynamicImports: lazy, fileName, imports, isEntry: entry, type: "chunk" });

describe("the precache list", () => {
  it("is the entry and its imports, each route it loads lazily and their imports, the stylesheets and the public files", () => {
    const bundle: Record<string, BundleFile> = {
      "assets/index-a.js": chunk("assets/index-a.js", {
        entry: true,
        imports: ["assets/vendor-b.js"],
        lazy: ["assets/inbox-d.js"],
      }),
      "assets/vendor-b.js": chunk("assets/vendor-b.js", { imports: ["assets/shared-c.js"] }),
      "assets/shared-c.js": chunk("assets/shared-c.js"),
      "assets/inbox-d.js": chunk("assets/inbox-d.js", {
        imports: ["assets/table-g.js", "assets/shared-c.js"],
        lazy: ["assets/grammar-h.js"],
      }),
      "assets/table-g.js": chunk("assets/table-g.js"),
      "assets/grammar-h.js": chunk("assets/grammar-h.js"),
      "assets/index-e.css": { fileName: "assets/index-e.css", type: "asset" },
      "assets/font-f.woff2": { fileName: "assets/font-f.woff2", type: "asset" },
    };
    expect(precacheOf(bundle, ["theme.js", "icons/icon-192.png"])).toEqual([
      "/assets/inbox-d.js",
      "/assets/index-a.js",
      "/assets/index-e.css",
      "/assets/shared-c.js",
      "/assets/table-g.js",
      "/assets/vendor-b.js",
      "/icons/icon-192.png",
      "/index.html",
      "/theme.js",
    ]);
  });
});

describe("the worker's source", () => {
  it("carries the build's version and precache list in place of its placeholders", () => {
    const source = renderWorker('const V = "__VERSION__"; const P = new Set(__PRECACHE__);', {
      precache: ["/index.html"],
      version: "0a1b",
    });
    expect(source).toBe('const V = "0a1b"; const P = new Set(["/index.html"]);');
  });

  it("carries the cache prefix and activation message type the page shares, so the two sides never drift", () => {
    const source = renderWorker(template, { precache: [], version: "0a1b" });
    expect(source).toContain(`const PREFIX = ${JSON.stringify(CACHE_PREFIX)};`);
    expect(source).toContain(`const ACTIVATED = ${JSON.stringify(SW_ACTIVATED)};`);
    expect(source).toContain('const PREFIX = "overlord-shell-";');
    expect(source).toContain('const ACTIVATED = "overlord-sw-activated";');
    expect(source).not.toMatch(/__[A-Z_]+__/u);
  });

  it("refuses a version that is not hex", () => {
    expect(() => renderWorker("", { precache: [], version: '"; evil()' })).toThrow(/hex/u);
  });
});

describe("the stamped index.html", () => {
  it("names its build right after the charset", () => {
    expect(stampIndex('<head>\n    <meta charset="UTF-8" />\n    <title>', "0a1b")).toBe(
      '<head>\n    <meta charset="UTF-8" />\n    <meta name="overlord-build" content="0a1b" />\n    <title>',
    );
  });

  it("refuses an index.html with no charset meta", () => {
    expect(() => stampIndex("<head></head>", "0a1b")).toThrow(/charset/u);
  });
});
