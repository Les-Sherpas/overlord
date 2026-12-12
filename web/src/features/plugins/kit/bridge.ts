/**
 * The Overlord plugin kit, injected by overlordd into a plugin screen's page (README section 3); built as one classic
 * script to `dist/plugin-kit/plugin-bridge.js` (`vite-plugin-plugin-kit.ts`).
 */
import { install } from "./bridgeCore";

install(window);
