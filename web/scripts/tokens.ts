/**
 * Writes `src/tokens.css`, the design tokens `index.css` imports, from the data in `packages/core/src/tokens`: run
 * `bun run scripts/tokens.ts` in `web/` after changing a token. The output is committed; `scripts/tokens.test.ts` fails
 * when it is stale.
 */
import { writeFile } from "node:fs/promises";
import { join } from "node:path";
import { renderTokensCss } from "@overlord/core/tokens/css";
import { tokens } from "@overlord/core/tokens/tokens";

await writeFile(join(import.meta.dir, "..", "src", "tokens.css"), renderTokensCss(tokens));
