/**
 * The Reading setting's other faces, self-hosted from fontsource (OFL 1.1): only their latin and latin-ext variable
 * files, which hold every French letter (`latin-ext` only `Ÿ`). A face is registered once chosen; the browser then
 * fetches a file only when text in its range and style is drawn, so a reader who keeps the default Mono (or Geist),
 * both bundled by `index.css`, downloads none, and one who reads no italic never fetches the italic. `swap` shows the
 * bundled face until the face arrives; `index.css` sets `font-size-adjust` on the chat so the swap keeps the same
 * apparent size.
 */
import atkinsonExtItalic from "@fontsource-variable/atkinson-hyperlegible-next/files/atkinson-hyperlegible-next-latin-ext-wght-italic.woff2?url";
import atkinsonExt from "@fontsource-variable/atkinson-hyperlegible-next/files/atkinson-hyperlegible-next-latin-ext-wght-normal.woff2?url";
import atkinsonItalic from "@fontsource-variable/atkinson-hyperlegible-next/files/atkinson-hyperlegible-next-latin-wght-italic.woff2?url";
import atkinson from "@fontsource-variable/atkinson-hyperlegible-next/files/atkinson-hyperlegible-next-latin-wght-normal.woff2?url";
import literataExtItalic from "@fontsource-variable/literata/files/literata-latin-ext-wght-italic.woff2?url";
import literataExt from "@fontsource-variable/literata/files/literata-latin-ext-wght-normal.woff2?url";
import literataItalic from "@fontsource-variable/literata/files/literata-latin-wght-italic.woff2?url";
import literata from "@fontsource-variable/literata/files/literata-latin-wght-normal.woff2?url";

/** fontsource's own ranges for its `latin` and `latin-ext` subsets. */
const LATIN =
  "U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD";
const LATIN_EXT =
  "U+0100-02BA,U+02BD-02C5,U+02C7-02CC,U+02CE-02D7,U+02DD-02FF,U+0304,U+0308,U+0329,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C0,U+2113,U+2C60-2C7F,U+A720-A7FF";

type Face = {
  readonly family: string;
  readonly weight: string;
  readonly files: readonly {
    readonly url: string;
    readonly style: "normal" | "italic";
    readonly range: string;
  }[];
};

/** The family names `index.css` stacks for each choice. */
const FACES: Readonly<Record<"atkinson" | "literata", Face>> = {
  atkinson: {
    // i18n-ignore: a font family name
    family: "Atkinson Hyperlegible Next Variable",
    files: [
      { range: LATIN, style: "normal", url: atkinson },
      { range: LATIN_EXT, style: "normal", url: atkinsonExt },
      { range: LATIN, style: "italic", url: atkinsonItalic },
      { range: LATIN_EXT, style: "italic", url: atkinsonExtItalic },
    ],
    weight: "200 800",
  },
  literata: {
    // i18n-ignore: a font family name
    family: "Literata Variable",
    files: [
      { range: LATIN, style: "normal", url: literata },
      { range: LATIN_EXT, style: "normal", url: literataExt },
      { range: LATIN, style: "italic", url: literataItalic },
      { range: LATIN_EXT, style: "italic", url: literataExtItalic },
    ],
    weight: "200 900",
  },
};

const registered = new Set<keyof typeof FACES>();

/** Register `font`'s faces with the document, once. A browser without the FontFace API keeps Geist. */
export function loadReadingFont(font: keyof typeof FACES): void {
  if (registered.has(font) || typeof FontFace === "undefined" || !("fonts" in document)) {
    return;
  }
  registered.add(font);
  const face = FACES[font];
  for (const file of face.files) {
    document.fonts.add(
      new FontFace(face.family, `url("${file.url}") format("woff2")`, {
        display: "swap",
        style: file.style,
        unicodeRange: file.range,
        weight: face.weight,
      }),
    );
  }
}
