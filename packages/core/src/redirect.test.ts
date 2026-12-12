import { describe, expect, it } from "vitest";
import { sameOrigin } from "./redirect";

const ORIGIN = "http://workspace.test";

describe("sameOrigin", () => {
  it("keeps a path on the origin, its search and hash included", () => {
    expect(sameOrigin("/sessions/Cid?project=%2Fp#end", ORIGIN)).toBe(
      "/sessions/Cid?project=%2Fp#end",
    );
  });

  it("sends anything else home: none, relative, absolute, protocol-relative, backslashed", () => {
    for (const target of [
      undefined,
      "",
      "agents",
      "http://evil.test/",
      "//evil.test",
      "/\\evil.test",
      "/\\/evil.test",
      "/\t/evil.test",
    ]) {
      expect(sameOrigin(target, ORIGIN)).toBe("/");
    }
  });
});
