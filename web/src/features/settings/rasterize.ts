/**
 * A picked picture made into what overlordd stores as a source's icon: a square PNG. Any picked type is redrawn here,
 * SVG included, so the server only ever receives pixels: an SVG drawn through an `<img>` runs none of its script, and
 * the PNG that comes out carries none.
 */

import { rasterizeText } from "./rasterize.i18n";

/** The types the picker offers. */
export const ACCEPTED = ["image/png", "image/jpeg", "image/webp", "image/svg+xml"] as const;

/** The largest file the picker takes. */
const PICK_MAX = 512 * 1024;

/** The square side the icon is drawn at: crisp at 32px on a 3× screen with room to spare. */
const ICON_SIDE = 256;

/** Why `file` is refused, or `null` when it can be drawn. */
export function checkPick(file: File): string | null {
  if (!(ACCEPTED as readonly string[]).includes(file.type)) {
    return rasterizeText("pickType");
  }
  if (file.size > PICK_MAX) {
    return rasterizeText("tooLarge", { kb: PICK_MAX / 1024 });
  }
  return null;
}

/**
 * `file` drawn whole inside an `ICON_SIDE` square, centred on a transparent ground, as a PNG. An SVG without a size
 * of its own fills the square.
 */
export async function rasterize(file: File): Promise<Blob> {
  const url = URL.createObjectURL(file);
  try {
    const image = new Image();
    image.src = url;
    await image.decode().catch((cause: unknown) => {
      throw new Error(rasterizeText("unreadable"), { cause });
    });
    const width = image.naturalWidth || ICON_SIDE;
    const height = image.naturalHeight || ICON_SIDE;
    const scale = ICON_SIDE / Math.max(width, height);
    const canvas = document.createElement("canvas");
    canvas.width = ICON_SIDE;
    canvas.height = ICON_SIDE;
    const context = canvas.getContext("2d");
    if (context === null) {
      throw new Error(rasterizeText("unreadable"));
    }
    const w = width * scale;
    const h = height * scale;
    context.imageSmoothingQuality = "high";
    context.drawImage(image, (ICON_SIDE - w) / 2, (ICON_SIDE - h) / 2, w, h);
    // The executor form: `web/`'s lib (ES2023) predates `Promise.withResolvers`.
    const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/png"));
    if (blob === null) {
      throw new Error(rasterizeText("unreadable"));
    }
    return blob;
  } finally {
    URL.revokeObjectURL(url);
  }
}

/** A blob's bytes as base64, as the upload's JSON carries them. */
export function base64Of(blob: Blob): Promise<string> {
  return new Promise((done, fail) => {
    const reader = new FileReader();
    reader.onload = () => done(String(reader.result).replace(/^data:[^,]*,/u, ""));
    reader.onerror = () => fail(reader.error ?? new Error(rasterizeText("unreadable")));
    reader.readAsDataURL(blob);
  });
}
