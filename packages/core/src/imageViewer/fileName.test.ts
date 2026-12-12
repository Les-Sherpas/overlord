import { describe, expect, it } from "vitest";
import { fileName } from "./fileName";

describe("fileName", () => {
  it("names a download from the name and the bytes' type", () => {
    expect(fileName("Image 1 of 2", "image/jpeg")).toBe("Image 1 of 2.jpg");
    expect(fileName("a/b:c", "")).toBe("abc.png");
    // An object URL carries no type: a picture file keeps its own extension rather than gaining `.png`.
    expect(fileName("shot.jpg", "")).toBe("shot.jpg");
    expect(fileName("shot.jpg", "image/png")).toBe("shot.jpg.png");
    expect(fileName("***", "image/webp")).toBe("image.webp");
  });
});
