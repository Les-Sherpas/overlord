/**
 * The Overlord bridge, injected by overlordd's proxy into an artifact page right after lavish's SDK (spec §3, §5);
 * built as one classic script to `dist/artifact-kit/bridge.js` (`vite-plugin-artifact-kit.ts`).
 */
import { install } from "./bridgeCore";

install(window);
