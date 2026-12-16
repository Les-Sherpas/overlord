/**
 * The PNG icons, rasterized from one source drawing, `public/icon.svg` (the favicon's mark at 512): run
 * `bun run icons` in `web/` after changing it. The outputs are committed, so a build needs no rasterizer; a unit test
 * (`src/sw/manifest.test.ts`) holds the PNGs' sizes to the manifest's.
 *
 * - `icon-192`, `icon-512`: the drawing as it is, rounded corners and all ("any" purpose).
 * - `maskable-512`, `apple-touch-icon` (180): full-bleed, the corners squared off, since Android's mask and iOS cut
 *   their own shape. The ring sits well inside the maskable safe zone (a circle of 40% the side's radius).
 */
import { mkdir, readFile } from "node:fs/promises";
import { join } from "node:path";
import sharp from "sharp";

const publicDir = join(import.meta.dir, "..", "public");
const outDir = join(publicDir, "icons");

const drawing = await readFile(join(publicDir, "icon.svg"), "utf8");
const bleed = drawing.replace(/ rx="[^"]*"/u, "");
if (bleed === drawing) {
  throw new Error("public/icon.svg: no rounded rect to square off for the full-bleed icons");
}

const render = (svg: string, viewBox: number, size: number) =>
  sharp(Buffer.from(svg), { density: 72 * (size / viewBox) * 4 })
    .resize(size, size)
    .png({ compressionLevel: 9 });

await mkdir(outDir, { recursive: true });
const icons = [
  { file: "icon-192.png", size: 192, svg: drawing },
  { file: "icon-512.png", size: 512, svg: drawing },
  { file: "maskable-512.png", size: 512, svg: bleed },
  { file: "apple-touch-icon.png", size: 180, svg: bleed },
] as const;
for (const { file, size, svg } of icons) {
  await render(svg, 512, size).toFile(join(outDir, file));
}

console.log(`wrote ${icons.map((i) => `public/icons/${i.file}`).join(", ")}`);
