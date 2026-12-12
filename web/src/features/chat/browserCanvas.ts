import { type Canvas, paint } from "@overlord/core/chat/images";

/** The browser's canvas, off screen: the encoder the chat's attached images go through. */
export const browserCanvas: Canvas<ImageBitmap> = {
  decode: (file) => createImageBitmap(file),
  encode: async (bitmap, size) => {
    const canvas = new OffscreenCanvas(size.width, size.height);
    const context = canvas.getContext("2d");
    if (context === null) {
      throw new Error("this browser cannot draw the image");
    }
    paint(context, bitmap, size);
    return canvas.convertToBlob(
      size.quality === undefined ? { type: size.type } : { quality: size.quality, type: size.type },
    );
  },
};
