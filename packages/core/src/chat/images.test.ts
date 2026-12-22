import type { ImageContent } from "@overlord/api/client/types.gen";
import { describe, expect, it } from "vitest";
import {
  admit,
  BODY_CAP,
  type Canvas,
  encodeImage,
  MAX_IMAGES,
  type Painter,
  paint,
} from "./images";

type FakeBitmap = {
  readonly width: number;
  readonly height: number;
  closed: boolean;
  close(): void;
};

/** A canvas that decodes every file to `width`×`height` and encodes to `jpeg` (or `png`) bytes, recording draws. */
function fakeCanvas(
  size: { width: number; height: number },
  bytes: { jpeg: number[]; png?: number[] },
) {
  const draws: { width: number; height: number; type: string; quality: number | undefined }[] = [];
  const bitmaps: FakeBitmap[] = [];
  const canvas: Canvas<FakeBitmap> = {
    decode: async () => {
      const bitmap: FakeBitmap = {
        ...size,
        close() {
          bitmap.closed = true;
        },
        closed: false,
      };
      bitmaps.push(bitmap);
      return bitmap;
    },
    encode: async (_bitmap, want) => {
      draws.push({
        height: want.height,
        quality: want.quality,
        type: want.type,
        width: want.width,
      });
      return new Blob(
        [new Uint8Array(want.type === "image/png" ? (bytes.png ?? []) : bytes.jpeg)],
        { type: want.type },
      );
    },
  };
  return { bitmaps, canvas, draws };
}

function image(data: string): ImageContent {
  return { data, mimeType: "image/jpeg", type: "image" };
}

/** A 2D context that records each call, with the fill style a fill used. */
function recorder() {
  const calls: string[] = [];
  const context: Painter<string> = {
    // biome-ignore lint/complexity/useMaxParams: the Painter interface's drawImage takes these five.
    drawImage: (image, dx, dy, dw, dh) => {
      calls.push(`draw ${image} ${dx},${dy} ${dw}×${dh}`);
    },
    fillRect: (x, y, width, height) => {
      calls.push(`fill ${String(context.fillStyle)} ${x},${y} ${width}×${height}`);
    },
    fillStyle: "#000",
  };
  return { calls, context };
}

describe("paint", () => {
  it("lays a JPEG on white before the image: a transparent pixel encodes white, never black", () => {
    const { calls, context } = recorder();
    paint(context, "shot", { height: 20, type: "image/jpeg", width: 30 });
    expect(calls).toEqual(["fill #fff 0,0 30×20", "draw shot 0,0 30×20"]);
  });

  it("draws a PNG alone, its transparency kept", () => {
    const { calls, context } = recorder();
    paint(context, "shot", { height: 20, type: "image/png", width: 30 });
    expect(calls).toEqual(["draw shot 0,0 30×20"]);
  });
});

describe("encodeImage", () => {
  it("scales a 4000×3000 image to a 1568 px long edge and encodes it as JPEG 0.85", async () => {
    const { bitmaps, canvas, draws } = fakeCanvas(
      { height: 3000, width: 4000 },
      { jpeg: [1, 2, 3] },
    );
    const encoded = await encodeImage(
      new Blob([new Uint8Array(10)], { type: "image/jpeg" }),
      canvas,
    );
    expect(draws).toEqual([{ height: 1176, quality: 0.85, type: "image/jpeg", width: 1568 }]);
    expect(encoded).toEqual({ data: "AQID", mimeType: "image/jpeg", type: "image" });
    expect(bitmaps.every((b) => b.closed)).toBe(true);
  });

  it("scales a portrait image by its height", async () => {
    const { canvas, draws } = fakeCanvas({ height: 4000, width: 1000 }, { jpeg: [1] });
    await encodeImage(new Blob([], { type: "image/webp" }), canvas);
    expect(draws[0]).toMatchObject({ height: 1568, width: 392 });
  });

  it.each([
    [
      { height: 1, width: 4000 },
      { height: 1, width: 1568 },
    ],
    [
      { height: 4000, width: 1 },
      { height: 1568, width: 1 },
    ],
  ])("keeps both canvas dimensions nonzero when scaling %j", async (size, expected) => {
    const { canvas, draws } = fakeCanvas(size, { jpeg: [1] });
    await encodeImage(new Blob([], { type: "image/png" }), canvas);
    expect(draws).toMatchObject([expected, expected]);
  });

  it("keeps a PNG that needs no scaling when it is smaller than its JPEG", async () => {
    const { canvas } = fakeCanvas({ height: 100, width: 100 }, { jpeg: [1, 2, 3, 4, 5, 6] });
    const encoded = await encodeImage(
      new Blob([new Uint8Array([9, 9])], { type: "image/png" }),
      canvas,
    );
    expect(encoded).toEqual({ data: "CQk=", mimeType: "image/png", type: "image" });
  });

  it("keeps the scaled PNG of a large PNG when it is smaller than its JPEG", async () => {
    const { canvas, draws } = fakeCanvas(
      { height: 2000, width: 3136 },
      { jpeg: [1, 2, 3], png: [7] },
    );
    const encoded = await encodeImage(
      new Blob([new Uint8Array(50)], { type: "image/png" }),
      canvas,
    );
    expect(draws.map((d) => d.type)).toEqual(["image/jpeg", "image/png"]);
    expect(draws[1]).toMatchObject({ height: 1000, width: 1568 });
    expect(encoded).toEqual({ data: "Bw==", mimeType: "image/png", type: "image" });
  });
});

describe("admit", () => {
  it("adds an image that fits", () => {
    const result = admit([image("AAAA")], image("BBBB"));
    expect(result).toEqual({ images: [image("AAAA"), image("BBBB")] });
  });

  it("refuses a fifth image", () => {
    const four = Array.from({ length: MAX_IMAGES }, () => image("AAAA"));
    const result = admit(four, image("BBBB"));
    expect(result).toEqual({ refused: expect.stringContaining("4 images") });
  });

  it("refuses an image whose set exceeds the 960 KiB body", () => {
    const half = "A".repeat(BODY_CAP / 2);
    const result = admit([image(half)], image(half));
    expect(result).toEqual({ refused: expect.stringContaining("960 KiB") });
  });
});
