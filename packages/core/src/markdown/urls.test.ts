import { describe, expect, it } from "vitest";
import { hostPath, safeUrl } from "./urls";

describe("safeUrl", () => {
  it("keeps a URL on a safe protocol or none, and drops any other", () => {
    expect(safeUrl("https://example.com/a", "href")).toBe("https://example.com/a");
    expect(safeUrl("mailto:a@b.c", "href")).toBe("mailto:a@b.c");
    expect(safeUrl("docs/a:b.md", "href")).toBe("docs/a:b.md");
    expect(safeUrl("javascript:alert(1)", "href")).toBe("");
    expect(safeUrl("data:text/html,x", "src")).toBe("");
  });

  it("keeps a file:// picture, a path's own link and the streaming placeholders", () => {
    expect(safeUrl("file:///tmp/a.png", "src")).toBe("file:///tmp/a.png");
    expect(safeUrl("file:///tmp/a.png", "href")).toBe("");
    expect(safeUrl("overlord-file:/tmp/a.ts", "href")).toBe("overlord-file:/tmp/a.ts");
    expect(safeUrl("streamdown:incomplete-link", "href")).toBe("streamdown:incomplete-link");
  });
});

describe("hostPath", () => {
  it("is the host path of an absolute path or a file:// URL, decoded", () => {
    expect(hostPath("/tmp/a%20b.png")).toBe("/tmp/a b.png");
    expect(hostPath("file:///tmp/a%20b.png")).toBe("/tmp/a b.png");
  });

  it("is null for any other URL, a malformed escape included", () => {
    expect(hostPath("https://example.com/a.png")).toBeNull();
    expect(hostPath("//example.com/a.png")).toBeNull();
    expect(hostPath("a.png")).toBeNull();
    expect(hostPath("/tmp/%ZZ.png")).toBeNull();
  });
});
