import { describe, expect, it } from "vitest";
import { renderTokensCss } from "./css";
import { tokens } from "./tokens";

describe("renderTokensCss", () => {
  const css = renderTokensCss(tokens);

  it("is deterministic", () => {
    expect(renderTokensCss(tokens)).toBe(css);
  });
});
