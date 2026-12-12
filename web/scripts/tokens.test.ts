// @vitest-environment node
import { readFileSync } from "node:fs";
import { renderTokensCss } from "@overlord/core/tokens/css";
import { tokens } from "@overlord/core/tokens/tokens";
import { describe, expect, it } from "vitest";

describe("src/tokens.css", () => {
  it("is what the token data renders to (run `bun run scripts/tokens.ts` after changing a token)", () => {
    const committed = readFileSync(new URL("../src/tokens.css", import.meta.url), "utf8");
    expect(committed).toBe(renderTokensCss(tokens));
  });
});
