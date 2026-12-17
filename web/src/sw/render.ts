/**
 * What a production build's service worker precaches and the worker's source, from the build's output. Pure, so the
 * Vite plugin (`vite-plugin-pwa.ts`) and the worker's tests share it.
 */

/** A chunk or asset of the build, as Rollup's bundle describes it. */
export type BundleFile =
  | {
      readonly dynamicImports: readonly string[];
      readonly fileName: string;
      readonly imports: readonly string[];
      readonly isEntry: boolean;
      readonly type: "chunk";
    }
  | { readonly fileName: string; readonly type: "asset" };

/** The name every shell cache starts with, the worker's (`sw/worker.js`) and the kill switch's alike. */
export const CACHE_PREFIX = "overlord-shell-";

/** The message type the worker posts to every page once a new build took over, with its `version`. */
export const SW_ACTIVATED = "overlord-sw-activated";

/** The meta tag that names the build in its `index.html`, which a page compares with the worker's version. */
export const BUILD_META = "overlord-build";

/**
 * The app shell: `index.html`, every stylesheet, the public files (theme script, manifest, icons), and the code the
 * app needs to draw any page: the entry chunks with what they import statically, then each chunk they load lazily
 * (a route's component, under TanStack's code splitting) with what it imports statically. A page's own lazy imports
 * (a grammar, a viewer) stay out; the worker caches each the first time it is fetched. Sorted, so the same build
 * lists the same shell.
 */
export function precacheOf(
  bundle: Readonly<Record<string, BundleFile>>,
  publicFiles: readonly string[],
): string[] {
  const shell = new Set<string>();
  /** `fileName` and its static imports; the lazy imports met on the way, to load one level down. */
  const visit = (fileName: string, lazy: string[]): void => {
    const file = bundle[fileName];
    if (file === undefined || shell.has(file.fileName)) {
      return;
    }
    shell.add(file.fileName);
    if (file.type === "chunk") {
      lazy.push(...file.dynamicImports);
      for (const imported of file.imports) {
        visit(imported, lazy);
      }
    }
  };
  const routes: string[] = [];
  for (const file of Object.values(bundle)) {
    if (file.type === "chunk" && file.isEntry) {
      visit(file.fileName, routes);
    } else if (file.type === "asset" && file.fileName.endsWith(".css")) {
      shell.add(file.fileName);
    }
  }
  for (const route of routes) {
    visit(route, []);
  }
  const paths = [...shell, ...publicFiles].map((file) => `/${file.replace(/^\//u, "")}`);
  return ["/index.html", ...new Set(paths)].sort();
}

/**
 * The worker's source with this build's version and precache list, and the cache prefix and activation message type
 * the page shares with it, in place of its placeholders.
 */
export function renderWorker(
  template: string,
  build: { readonly precache: readonly string[]; readonly version: string },
): string {
  if (!/^[0-9a-f]+$/u.test(build.version)) {
    throw new Error(`a build version is hex, not ${JSON.stringify(build.version)}`);
  }
  return template
    .replace('"__VERSION__"', JSON.stringify(build.version))
    .replace("__PRECACHE__", JSON.stringify(build.precache))
    .replace('"__CACHE_PREFIX__"', JSON.stringify(CACHE_PREFIX))
    .replace('"__ACTIVATED__"', JSON.stringify(SW_ACTIVATED));
}

/** `index.html` naming its build, the tag right after the charset so it is read before anything runs. */
export function stampIndex(html: string, version: string): string {
  // i18n-ignore: HTML markup, not text
  const tag = `<meta name="${BUILD_META}" content="${version}" />`;
  const stamped = html.replace(/(<meta charset="[^"]*"\s*\/?>)/u, `$1\n    ${tag}`);
  if (stamped === html) {
    throw new Error("index.html has no charset meta to stamp the build after");
  }
  return stamped;
}
