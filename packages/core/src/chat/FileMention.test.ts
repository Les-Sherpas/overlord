import { describe, expect, it } from "vitest";
import { fileNotice, fileSuggestion } from "./FileMention";

describe("fileSuggestion", () => {
  it("makes a file a chip of its path, extensionless ones too", () => {
    expect(fileSuggestion("Makefile")).toEqual({
      chip: { kind: "file", path: "Makefile" },
      insert: "@Makefile ",
      key: "Makefile",
      label: "@Makefile",
    });
  });

  it("makes a folder a chip of its path with its slash, marked as a folder", () => {
    expect(fileSuggestion("src/app/")).toEqual({
      chip: { kind: "file", path: "src/app/" },
      detail: "Folder",
      insert: "@src/app/ ",
      key: "src/app/",
      label: "@src/app/",
    });
  });
});

describe("fileNotice", () => {
  const settled = { error: null, rows: 0, settled: true };

  it("says nothing while rows show or the first read is out", () => {
    expect(fileNotice("a", { ...settled, rows: 2 })).toBeNull();
    expect(fileNotice("a", { ...settled, settled: false })).toBeNull();
  });

  it("says that nothing matches the typed path, or that the folder holds no files", () => {
    expect(fileNotice("src/zz", settled)).toEqual({
      kind: "empty",
      text: "No file or folder matches @src/zz",
    });
    expect(fileNotice("", settled)).toEqual({ kind: "empty", text: "This folder has no files." });
  });

  it("gives overlordd's words when the read failed, even over rows of an earlier path", () => {
    expect(
      fileNotice("a", { error: { error: "no such session" }, rows: 3, settled: true }),
    ).toEqual({
      kind: "error",
      text: "Can't list files: no such session",
    });
  });
});
