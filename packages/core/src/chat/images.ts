/**
 * Images pasted or dropped into the composer. The agent reads each rpc command as one JSONL line of at most 1 MiB, so
 * overlordd caps a prompt's whole body at 960 KiB (413 above it): each image is scaled to a 1568 px long edge and
 * re-encoded as JPEG before it joins the prompt, and an image the body cannot hold is refused where it was added.
 */
import type { ImageContent, PromptBody } from "@overlord/api/client/types.gen";

export const MAX_IMAGES = 4;
/** The long edge an image is scaled down to, in pixels. */
const LONG_EDGE = 1568;
const JPEG_QUALITY = 0.85;
/** overlordd's cap on a prompt's request body, in bytes. */
export const BODY_CAP = 960 * 1024;

type Encoding = "image/jpeg" | "image/png";

/** A draw's or an encode's size and encoding; `quality` is the encoder's own, when it takes one. */
export type ImageSize = {
  readonly width: number;
  readonly height: number;
  readonly type: Encoding;
  readonly quality?: number | undefined;
};

/** What a decoded image tells about itself; `close` frees it. */
type Decoded = { readonly width: number; readonly height: number; close(): void };

/** The drawing surface: decodes a file, then draws the decoded image at a size and encodes it. */
export type Canvas<B extends Decoded> = {
  decode(file: Blob): Promise<B>;
  encode(bitmap: B, size: ImageSize): Promise<Blob>;
};

/** The part of a 2D context `paint` draws with. */
export type Painter<B> = {
  fillStyle: string | CanvasGradient | CanvasPattern;
  fillRect(x: number, y: number, width: number, height: number): void;
  drawImage(image: B, dx: number, dy: number, dw: number, dh: number): void;
};

/**
 * `bitmap` drawn at `size` for an encoding: under a JPEG, on white first, since JPEG has no alpha and a transparent
 * pixel (a PNG screenshot's background) would otherwise encode black.
 */
export function paint<B>(context: Painter<B>, bitmap: B, size: ImageSize): void {
  if (size.type === "image/jpeg") {
    context.fillStyle = "#fff";
    context.fillRect(0, 0, size.width, size.height);
  }
  context.drawImage(bitmap, 0, 0, size.width, size.height);
}

/** `width`×`height` shrunk so the long edge is at most `LONG_EDGE`, never enlarged. */
function scaled(width: number, height: number): { width: number; height: number } {
  const ratio = Math.min(1, LONG_EDGE / Math.max(width, height));
  return {
    height: Math.max(1, Math.round(height * ratio)),
    width: Math.max(1, Math.round(width * ratio)),
  };
}

async function base64(blob: Blob): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  const CHUNK = 0x8000;
  let binary = "";
  for (let at = 0; at < bytes.length; at += CHUNK) {
    binary += String.fromCharCode(...bytes.subarray(at, at + CHUNK));
  }
  return btoa(binary);
}

/**
 * `file` as a prompt image: drawn at most `LONG_EDGE` px on its long edge and encoded as JPEG at `JPEG_QUALITY`; a
 * PNG stays a PNG (the original when it needs no scaling) when that is smaller.
 */
export async function encodeImage<B extends Decoded>(
  file: Blob,
  canvas: Canvas<B>,
): Promise<ImageContent> {
  const bitmap = await canvas.decode(file);
  try {
    const size = scaled(bitmap.width, bitmap.height);
    const jpeg = await canvas.encode(bitmap, {
      height: size.height,
      quality: JPEG_QUALITY,
      type: "image/jpeg",
      width: size.width,
    });
    let best: Blob = jpeg;
    if (file.type === "image/png") {
      const same = size.width === bitmap.width && size.height === bitmap.height;
      const png = same
        ? file
        : await canvas.encode(bitmap, {
            height: size.height,
            type: "image/png",
            width: size.width,
          });
      best = png.size < jpeg.size ? png : jpeg;
    }
    return {
      data: await base64(best),
      mimeType: best === jpeg ? "image/jpeg" : "image/png",
      type: "image",
    };
  } finally {
    bitmap.close();
  }
}

/** The SHA-256 of `file`'s bytes in hex: two copies of one picture share it. */
export async function digestOf(file: Blob): Promise<string> {
  const hash = await crypto.subtle.digest("SHA-256", await file.arrayBuffer());
  return Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

/** The bytes `body` takes on the wire, as overlordd measures the request. */
export function bodyBytes(body: PromptBody): number {
  return new TextEncoder().encode(JSON.stringify(body)).length;
}

/** `current` with `next` added, or why it cannot be: a fifth image, or a set the prompt body cannot hold. */
export function admit(
  current: readonly ImageContent[],
  next: ImageContent,
): { images: ImageContent[] } | { refused: string } {
  if (current.length >= MAX_IMAGES) {
    return { refused: `A prompt carries at most ${MAX_IMAGES} images.` };
  }
  const images = [...current, next];
  if (bodyBytes({ images, message: "" }) > BODY_CAP) {
    return {
      refused:
        current.length === 0
          ? "The image is over 960 KiB even scaled down."
          : "The images together are over the prompt's 960 KiB.",
    };
  }
  return { images };
}
