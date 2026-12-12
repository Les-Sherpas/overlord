import { describe, expect, it } from "vitest";
import { sizeWords } from "../files/size";
import {
  type AttachedFile,
  stillUploading,
  UPLOAD_MAX,
  uploadRefusal,
  withAttachedFiles,
} from "./files";

const MB = 1024 * 1024;

function attached(path: string | null, name = "clip.mp4"): AttachedFile {
  return { id: 1, name, path, size: 11_296_009, type: "video/mp4" };
}

describe("an attached file", () => {
  it("attaches up to overlordd's 100 MB cap, and above it says its size, the cap and what to do", () => {
    expect(uploadRefusal({ name: "clip.mp4", size: UPLOAD_MAX })).toBeNull();
    expect(uploadRefusal({ name: "talk.mov", size: 140 * MB })).toBe(
      "talk.mov is 140.0 MB: a prompt attaches files up to 100.0 MB. Cut or compress it, or give the agent its path on the host.",
    );
  });

  it("goes into the prompt as a line naming its path, type and size, after the message", () => {
    expect(withAttachedFiles("what is wrong here?", [attached("/s/uploads/1-clip.mp4")])).toBe(
      "what is wrong here?\n\nAttached file: /s/uploads/1-clip.mp4 (video/mp4, 10.8 MB)",
    );
    expect(withAttachedFiles("", [attached("/s/a.bin", "a.bin")])).toBe(
      "Attached file: /s/a.bin (video/mp4, 10.8 MB)",
    );
    expect(
      withAttachedFiles("", [{ ...attached("/s/a"), type: "" }]).endsWith(
        "(unknown type, 10.8 MB)",
      ),
    ).toBe(true);
  });

  it("holds the prompt while it uploads, and is no line of it until stored", () => {
    const files = [attached("/s/one.mp4", "one.mp4"), attached(null, "two.mp4")];
    expect(stillUploading(files)?.name).toBe("two.mp4");
    expect(stillUploading([attached("/s/one.mp4")])).toBeUndefined();
    expect(withAttachedFiles("hi", [attached(null)])).toBe("hi");
  });
});

describe("a size in words", () => {
  it("reads bytes, then KB, then MB to one decimal", () => {
    expect([sizeWords(812), sizeWords(34 * 1024), sizeWords(9.44 * MB)]).toEqual([
      "812 B",
      "34 KB",
      "9.4 MB",
    ]);
  });
});
