import { describe, expect, it } from "vitest";
import {
  bare,
  docTarget,
  FILE_SCHEME,
  fileOfUrl,
  isPathCandidate,
  isPicturePath,
  pathCandidates,
} from "./paths";

describe("a path candidate", () => {
  it.each([
    ["/Users/octocat/notes.md", true],
    ["~/.local/state/overlord/shared/merge-graph-research.md", true],
    ["./run.sh", true],
    ["../web/package.json", true],
    ["src/swarm/merge-run.ts", true],
    ["src/swarm/merge-run.ts:142", true],
    ["src/swarm/merge-run.ts:142:7", true],
    ["/tmp/out.log:3", true],
    ["https://example.com/a/b.md", false],
    ["//cdn.example.com/a.js", false],
    ["and/or", false],
    ["1/2", false],
    ["v1.2/3", false],
    ["2026/11/27.md", false],
    ["~/", false],
    ["/", false],
    ["notes.md", false],
  ])("%s → %s", (token, want) => {
    expect(isPathCandidate(token)).toBe(want);
  });

  it("strips the punctuation prose wraps a path in, keeping its :line", () => {
    expect(bare("(src/a.ts:12).")).toBe("src/a.ts:12");
    expect(bare("`~/notes.md`,")).toBe("~/notes.md");
    expect(bare("docs/plan.md:")).toBe("docs/plan.md");
    expect(bare('"/tmp/x.txt"')).toBe("/tmp/x.txt");
  });

  it("finds each distinct candidate in a session's markdown, in order", () => {
    const text =
      "Research written: `~/.local/state/overlord/shared/merge-graph-research.md`. The train is in src/swarm/merge-train.ts:142, see https://x.com/a/b.md and/or `src/swarm/merge-train.ts:142` again.";
    expect(pathCandidates(text)).toEqual([
      "~/.local/state/overlord/shared/merge-graph-research.md",
      "src/swarm/merge-train.ts:142",
    ]);
  });

  it("reads back the path a plugin link names, and nothing from any other URL", () => {
    expect(fileOfUrl(`${FILE_SCHEME}${encodeURIComponent("src/a b.ts:3")}`)).toBe("src/a b.ts:3");
    expect(fileOfUrl("https://example.com")).toBeNull();
  });
});

describe("where a URL in a Markdown file leads", () => {
  const DIR = "/state/docs/reports/ticket-panel-rework";
  const file = (path: string) => ({ kind: "file", path });

  it.each([
    ["shot.png", "/state/docs/reports/ticket-panel-rework/shot.png"],
    ["./shot.png", "/state/docs/reports/ticket-panel-rework/shot.png"],
    [
      "ticket-panel-rework/after-dark.png",
      "/state/docs/reports/ticket-panel-rework/ticket-panel-rework/after-dark.png",
    ],
    ["../other.md", "/state/docs/reports/other.md"],
    ["a/../b/./c.md", "/state/docs/reports/ticket-panel-rework/b/c.md"],
    ["my%20shot.png", "/state/docs/reports/ticket-panel-rework/my shot.png"],
    ["my shot.png", "/state/docs/reports/ticket-panel-rework/my shot.png"],
    ["100%.png", "/state/docs/reports/ticket-panel-rework/100%.png"],
    ["notes.md#part-two", "/state/docs/reports/ticket-panel-rework/notes.md"],
    ["notes.md?raw=1", "/state/docs/reports/ticket-panel-rework/notes.md"],
    ["../../../../../../../etc/hosts", "/etc/hosts"],
  ])("resolves %s from the file's folder", (url, path) => {
    expect(docTarget(DIR, url)).toEqual(file(path));
  });

  it("names a heading by #id, and no file by anything absolute, with a scheme, or empty", () => {
    expect(docTarget(DIR, "#the-state-line")).toEqual({ id: "the-state-line", kind: "fragment" });
    expect(docTarget(DIR, "#a%20b")).toEqual({ id: "a b", kind: "fragment" });
    for (const url of [
      "/etc/hosts",
      "//cdn.example.com/a.png",
      "https://x.com/a.png",
      "mailto:a@b.c",
      "?x=1",
    ]) {
      expect(docTarget(DIR, url)).toBeNull();
    }
  });

  it("tells a picture by its extension", () => {
    expect(isPicturePath("/a/b.PNG")).toBe(true);
    expect(isPicturePath("/a/b.md")).toBe(false);
  });
});
