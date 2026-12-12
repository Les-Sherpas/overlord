import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ACCEPTED, base64Of, checkPick, rasterize } from "./rasterize";

const file = (type: string, size = 10) => new File([new Uint8Array(size)], "icon", { type });

describe("checkPick", () => {
  it("takes every type the picker offers", () => {
    for (const type of ACCEPTED) {
      expect(checkPick(file(type))).toBeNull();
    }
  });

  it("refuses a type it cannot redraw", () => {
    expect(checkPick(file("image/gif"))).toBe("Pick a PNG, JPEG, WebP or SVG image.");
    expect(checkPick(file(""))).toBe("Pick a PNG, JPEG, WebP or SVG image.");
  });

  it("refuses a file over 512 KB, and takes one of exactly that size", () => {
    expect(checkPick(file("image/png", 512 * 1024 + 1))).toBe(
      "This image is over 512 KB: pick a smaller one.",
    );
    expect(checkPick(file("image/png", 512 * 1024))).toBeNull();
  });
});

describe("rasterize", () => {
  const drawImage = vi.fn();
  let decoded: Promise<void>;
  let natural = { height: 100, width: 200 };
  let toBlob: (done: (blob: Blob | null) => void) => void;
  let context: object | null;

  beforeEach(() => {
    decoded = Promise.resolve();
    natural = { height: 100, width: 200 };
    toBlob = (done) => done(new Blob(["png"], { type: "image/png" }));
    context = { drawImage, imageSmoothingQuality: "low" };
    vi.stubGlobal(
      "Image",
      class {
        src = "";
        get naturalWidth() {
          return natural.width;
        }
        get naturalHeight() {
          return natural.height;
        }
        decode() {
          return decoded;
        }
      },
    );
    vi.stubGlobal("URL", {
      createObjectURL: vi.fn(() => "blob:icon"),
      revokeObjectURL: vi.fn(),
    });
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockImplementation(() => context as never);
    vi.spyOn(HTMLCanvasElement.prototype, "toBlob").mockImplementation((done) => toBlob(done));
  });

  afterEach(() => drawImage.mockReset());

  it("draws a wide picture whole, centred on a 256-pixel square, and hands back the PNG", async () => {
    const png = await rasterize(file("image/webp"));
    expect(png.type).toBe("image/png");
    // 200x100 scaled by 1.28 is 256x128, centred vertically.
    expect(drawImage).toHaveBeenCalledWith(expect.anything(), 0, 64, 256, 128);
    expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:icon");
  });

  it("fills the square with a picture that has no size of its own, as an SVG may", async () => {
    natural = { height: 0, width: 0 };
    await rasterize(file("image/svg+xml"));
    expect(drawImage).toHaveBeenCalledWith(expect.anything(), 0, 0, 256, 256);
  });

  it("says the image could not be read when it does not decode, and still lets go of its URL", async () => {
    decoded = Promise.reject(new Error("bad bytes"));
    await expect(rasterize(file("image/png"))).rejects.toThrow("This image could not be read.");
    expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:icon");
  });

  it("says the image could not be read when the canvas has no context or makes no PNG", async () => {
    context = null;
    await expect(rasterize(file("image/png"))).rejects.toThrow("This image could not be read.");
    context = { drawImage, imageSmoothingQuality: "low" };
    toBlob = (done) => done(null);
    await expect(rasterize(file("image/png"))).rejects.toThrow("This image could not be read.");
  });
});

describe("base64Of", () => {
  it("is the blob's bytes as base64, without the data URL's head", async () => {
    expect(await base64Of(new Blob(["hello"], { type: "text/plain" }))).toBe("aGVsbG8=");
  });
});
