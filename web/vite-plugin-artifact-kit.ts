/**
 * The Overlord kit an artifact page loads through overlordd's proxy (`/lavish/v/<cap>/_overlord/<file>`, spec §3,
 * §5), written to `dist/artifact-kit/` once the SPA is built: `theme.css` and its fonts (`scripts/artifact-kit.ts`),
 * and `bridge.js`, `src/features/artifacts/kit/bridge.ts` built as one classic script (an opaque-origin page loads it
 * without CORS). Outside the SPA's bundle, so the service worker never precaches it.
 */
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build, type Plugin } from "vite";
import { fontFiles, kitCss } from "./scripts/artifact-kit.ts";

/** The kit's folder under the build's output, where overlordd's proxy reads `_overlord/<file>`. */
export const KIT_DIR = "artifact-kit";

const BRIDGE = fileURLToPath(new URL("src/features/artifacts/kit/bridge.ts", import.meta.url));

export function artifactKitPlugin(): Plugin {
  let outDir = "";
  return {
    apply: "build",
    async closeBundle() {
      const kit = join(outDir, KIT_DIR);
      mkdirSync(kit, { recursive: true });
      writeFileSync(join(kit, "theme.css"), kitCss());
      for (const font of fontFiles()) {
        copyFileSync(font.path, join(kit, font.name));
      }
      await build({
        build: {
          copyPublicDir: false,
          emptyOutDir: false,
          lib: {
            entry: BRIDGE,
            fileName: () => "bridge.js",
            formats: ["iife"],
            name: "overlordBridge",
          },
          outDir: kit,
        },
        configFile: false,
        logLevel: "warn",
      });
    },
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
    },
    name: "overlord-artifact-kit",
  };
}
