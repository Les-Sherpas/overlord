import { messages } from "@overlord/core/i18n/messages";

export const rasterizeText = messages({
  en: {
    pickType: "Pick a PNG, JPEG, WebP or SVG image.",
    tooLarge: "This image is over {kb} KB: pick a smaller one.",
    unreadable: "This image could not be read.",
  },
  fr: {
    pickType: "Choisissez une image PNG, JPEG, WebP ou SVG.",
    tooLarge: "Cette image dépasse {kb}\u00a0Ko\u00a0: choisissez-en une plus petite.",
    unreadable: "Cette image n'a pas pu être lue.",
  },
});
