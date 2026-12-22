import { describe, expect, it } from "vitest";
import { fileName } from "./fileName";

describe("fileName", () => {
  it("names a download from the name and the bytes' type", () => {
    expect(fileName("Image 1 of 2", "image/jpeg")).toBe("Image 1 of 2.jpg");
    expect(fileName("a/b:c", "")).toBe("abc.png");
    expect(fileName("shot.jpg", "")).toBe("shot.jpg");
    // On a blob URL the browser adds the extension from the attached MIME type.
    expect(fileName("Project diagram", null)).toBe("Project diagram");
    expect(fileName("shot.jpg", "image/png")).toBe("shot.jpg.png");
    expect(fileName("shot.JPEG", "image/jpeg")).toBe("shot.JPEG");
    expect(fileName("shot.png", "image/png")).toBe("shot.png");
    expect(fileName("Project diagram", "image/svg+xml;charset=utf-8")).toBe("Project diagram.svg");
    expect(fileName("***", "image/webp")).toBe("image.webp");
  });
});
