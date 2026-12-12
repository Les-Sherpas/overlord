/**
 * The Overlord kit a plugin screen's page loads through overlordd (`/plugins/v/<cap>/_overlord/<file>`, README section
 * 3), written to `dist/plugin-kit/` once the SPA is built: `plugin.css` and its fonts (`scripts/plugin-kit.ts`), and
 * `plugin-bridge.js`, `src/features/plugins/kit/bridge.ts` built as one classic script (an opaque-origin page loads it
 * without CORS). Outside the SPA's bundle, so the service worker never precaches it.
 */
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build, type Plugin } from "vite";
import { fontFiles } from "./scripts/artifact-kit.ts";
import { pluginCss } from "./scripts/plugin-kit.ts";

/** The kit's folder under the build's output, where overlordd reads `_overlord/<file>`. */
export const PLUGIN_KIT_DIR = "plugin-kit";

const BRIDGE = fileURLToPath(new URL("src/features/plugins/kit/bridge.ts", import.meta.url));

export function pluginKitPlugin(): Plugin {
  let outDir = "";
  return {
    apply: "build",
    async closeBundle() {
      const kit = join(outDir, PLUGIN_KIT_DIR);
      mkdirSync(kit, { recursive: true });
      writeFileSync(join(kit, "plugin.css"), pluginCss());
      for (const font of fontFiles()) {
        copyFileSync(font.path, join(kit, font.name));
      }
      await build({
        build: {
          copyPublicDir: false,
          emptyOutDir: false,
          lib: {
            entry: BRIDGE,
            fileName: () => "plugin-bridge.js",
            formats: ["iife"],
            name: "overlordPluginBridge",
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
    name: "overlord-plugin-kit",
  };
}
