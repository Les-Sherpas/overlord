/**
 * A production build's service worker: `src/sw/worker.js` with the build's precache list and version, written to
 * `dist/sw.js`, and the version stamped into `dist/index.html`. The version hashes every precached file, so a build
 * that changed nothing in the shell keeps its worker. The dev server never runs this: no worker there, so HMR and
 * `just web-fake` behave as before.
 *
 * Hand-rolled rather than `vite-plugin-pwa`: the policy is a hundred lines that must never cache `/api`, which a
 * Workbox config states only by omission, and it adds no dependency tree to the build.
 */
import { createHash } from "node:crypto";
import { readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import type { Plugin } from "vite";
import { precacheOf, renderWorker, stampIndex } from "./src/sw/render.ts";

/** Every file under `dir`, relative to it with `/` separators. */
function filesIn(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory()
      ? filesIn(path).map((file) => `${name}/${file}`)
      : [relative(dir, path)];
  });
}

export function pwaPlugin(): Plugin {
  let publicDir = "";
  return {
    apply: "build",
    configResolved(config) {
      ({ publicDir } = config);
    },
    name: "overlord-pwa",
    writeBundle(options, bundle) {
      const outDir = options.dir;
      if (outDir === undefined) {
        throw new Error("overlord-pwa: the build has no output directory");
      }
      const publicFiles = publicDir === "" ? [] : filesIn(publicDir);
      const precache = precacheOf(bundle, publicFiles);
      const hash = createHash("sha256");
      for (const path of precache) {
        hash
          .update(path)
          .update("\0")
          .update(readFileSync(join(outDir, path)))
          .update("\0");
      }
      const version = hash.digest("hex").slice(0, 16);
      const index = join(outDir, "index.html");
      writeFileSync(index, stampIndex(readFileSync(index, "utf8"), version));
      const template = readFileSync(
        fileURLToPath(new URL("src/sw/worker.js", import.meta.url)),
        "utf8",
      );
      writeFileSync(join(outDir, "sw.js"), renderWorker(template, { precache, version }));
    },
  };
}
