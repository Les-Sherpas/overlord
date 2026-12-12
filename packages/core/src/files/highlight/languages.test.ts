import { describe, expect, it } from "vitest";
import { LANGS, langOfFence, langOfPath } from "./languages";
import { linesOf } from "./protocol";

describe("langOfPath", () => {
  it.each([
    ["/w/src/a.ts", "typescript"],
    ["/w/a.TSX", "tsx"],
    ["/w/a.mjs", "javascript"],
    ["/w/run.zsh", "shellscript"],
    ["/w/a.h", "c"],
    ["/w/a.yml", "yaml"],
    ["/w/package.json", "json"],
    ["/w/App.vue", "vue"],
  ])("%s is %s", (path, lang) => {
    expect(langOfPath(path)).toBe(lang);
  });

  it.each(["/w/notes.md", "/w/out.log", "/w/Makefile", "/w/a.csv", "/w/.ts", "/w.ts/README"])(
    "%s is plain",
    (path) => {
      expect(langOfPath(path)).toBeNull();
    },
  );
});

describe("langOfFence", () => {
  it.each([
    ["ts", "typescript"],
    ["TypeScript", "typescript"],
    ["json", "json"],
    ["shell", "shellscript"],
    ["bash", "shellscript"],
    ["py", "python"],
  ])("%s is %s", (info, lang) => {
    expect(langOfFence(info)).toBe(lang);
  });

  it.each(["", "text", "mermaid", "diff"])("%s is plain", (info) => {
    expect(langOfFence(info)).toBeNull();
  });

  it("knows every language by its own id", () => {
    for (const lang of LANGS) {
      expect(langOfFence(lang)).toBe(lang);
    }
  });
});

describe("linesOf", () => {
  it("ends the last line at a final newline", () => {
    expect(linesOf("a\nb\n")).toEqual(["a", "b"]);
  });
  it("is one empty line for an empty file", () => {
    expect(linesOf("")).toEqual([""]);
  });
});
