/**
 * The PNG icons, rasterized from one source drawing, `public/icon.svg` (the favicon's mark at 512), and the Mac app's
 * icon, cut from its master artwork `packaging/macos/app/AppIcon.jpg`: run `bun run icons` in `web/` after changing
 * either. The outputs are committed, so a build needs no rasterizer; a unit test (`src/sw/manifest.test.ts`) holds the
 * PNGs' sizes to the manifest's.
 *
 * - `icon-192`, `icon-512`: the drawing as it is, rounded corners and all ("any" purpose).
 * - `maskable-512`, `apple-touch-icon` (180): full-bleed, the corners squared off, since Android's mask and iOS cut
 *   their own shape. The ring sits well inside the maskable safe zone (a circle of 40% the side's radius).
 * - `packaging/macos/app/AppIcon.icns`: the artwork's tile on Apple's macOS icon grid, an 824 body centred on a 1024
 *   canvas with a drop shadow, from 16@2x to 512@2x (macOS only on a Mac: it runs `sips` and `iconutil`).
 */
import { mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { $ } from "bun";
import sharp from "sharp";

const publicDir = join(import.meta.dir, "..", "public");
const outDir = join(publicDir, "icons");
const macDir = join(import.meta.dir, "..", "..", "packaging", "macos", "app");
const icnsFile = join(macDir, "AppIcon.icns");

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

// The artwork is a full-bleed tile on white with a baked shadow. The background is every unsaturated pixel connected to
// the border (the shadow included); the tile is the rest's bounding box, inset 3 px, cut like a macOS icon: flat sides
// and continuous corners, here a superellipse of exponent 3 over 35% of the side. That is the squarest such cut lying
// inside the artwork's own, rounder tile edge, so no white pixel survives as a halo.
const art = await sharp(join(macDir, "AppIcon.jpg"))
  .removeAlpha()
  .raw()
  .toBuffer({ resolveWithObject: true });
const { width: artW, height: artH, channels: artC } = art.info;
const background = (maxSaturation: number) => {
  const bg = new Uint8Array(artW * artH);
  const stack: number[] = [];
  for (let x = 0; x < artW; x++) stack.push(x, (artH - 1) * artW + x);
  for (let y = 0; y < artH; y++) stack.push(y * artW, y * artW + artW - 1);
  while (stack.length > 0) {
    const p = stack.pop() as number;
    const i = p * artC;
    const [r, g, b] = [art.data.readUInt8(i), art.data.readUInt8(i + 1), art.data.readUInt8(i + 2)];
    if (bg[p] || Math.max(r, g, b) - Math.min(r, g, b) >= maxSaturation) continue;
    bg[p] = 1;
    const x = p % artW;
    if (x > 0) stack.push(p - 1);
    if (x < artW - 1) stack.push(p + 1);
    if (p >= artW) stack.push(p - artW);
    if (p < artW * (artH - 1)) stack.push(p + artW);
  }
  return bg;
};
const bg = background(60);
let [left, top, right, bottom] = [artW, artH, -1, -1];
for (let p = 0; p < bg.length; p++) {
  if (bg[p]) continue;
  const [x, y] = [p % artW, Math.floor(p / artW)];
  [left, top, right, bottom] = [
    Math.min(left, x),
    Math.min(top, y),
    Math.max(right, x),
    Math.max(bottom, y),
  ];
}
const [tileW, tileH] = [right - left + 1, bottom - top + 1];
const [halfW, halfH, corner] = [tileW / 2 - 3, tileH / 2 - 3, tileW * 0.35];
const inTile = (x: number, y: number) => {
  const [ax, ay] = [Math.abs(x - tileW / 2), Math.abs(y - tileH / 2)];
  const dx = Math.max(0, ax - (halfW - corner)) / corner;
  const dy = Math.max(0, ay - (halfH - corner)) / corner;
  return ax <= halfW && ay <= halfH && dx ** 3 + dy ** 3 <= 1;
};
// Even the anti-aliased white rim of the tile (saturation under 90) must stay outside the cut.
const rim = background(90);
const tile = Buffer.alloc(tileW * tileH * 4);
for (let y = 0; y < tileH; y++) {
  for (let x = 0; x < tileW; x++) {
    const src = (top + y) * artW + left + x;
    // Coverage over a 4x4 grid of samples: a smooth edge once scaled down.
    let covered = 0;
    for (let sy = 0; sy < 4; sy++)
      for (let sx = 0; sx < 4; sx++)
        covered += inTile(x + (sx + 0.5) / 4, y + (sy + 0.5) / 4) ? 1 : 0;
    if (covered > 0 && rim[src]) {
      throw new Error(
        `AppIcon.jpg: the cut keeps background pixel (${left + x}, ${top + y}); widen the corner`,
      );
    }
    const o = (y * tileW + x) * 4;
    art.data.copy(tile, o, src * artC, src * artC + 3);
    tile[o + 3] = Math.round((covered / 16) * 255);
  }
}
// Apple's grid: the body fits 824 at the centre of 1024, kept at its aspect ratio; shadow 28% black, 10 down, 10 blur.
const body = await sharp(tile, { raw: { width: tileW, height: tileH, channels: 4 } })
  .resize(824, 824, { fit: "inside" })
  .raw()
  .toBuffer({ resolveWithObject: true });
const shade = Buffer.alloc(body.data.length);
for (let i = 3; i < shade.length; i += 4) shade[i] = Math.round(body.data.readUInt8(i) * 0.28);
const raw = { width: body.info.width, height: body.info.height, channels: 4 } as const;
const [bodyX, bodyY] = [(1024 - raw.width) >> 1, (1024 - raw.height) >> 1];
const shadow = await sharp({
  create: { width: 1024, height: 1024, channels: 4, background: "#0000" },
})
  .composite([{ input: shade, raw, left: bodyX, top: bodyY + 10 }])
  .png()
  .toBuffer();
const mac = await sharp(await sharp(shadow).blur(10).png().toBuffer())
  .composite([{ input: body.data, raw, left: bodyX, top: bodyY }])
  .png()
  .toBuffer();
// `iconutil` packs the iconset, as Apple's tools do; `sips` scales the 1024 master to each size. No 1x 16 and 32: iconutil
// stores them as the legacy ARGB types (`is32`/`ic04`, `il32`/`ic05`), which macOS 26 draws on a grey plate, and PNG in
// `icp4`/`icp5` draws as noise; without them macOS scales the 16@2x and 32@2x images down, clean.
const iconset = join(await mkdtemp(join(tmpdir(), "overlord-icon-")), "AppIcon.iconset");
await mkdir(iconset);
const master = join(iconset, "icon_512x512@2x.png");
await writeFile(master, mac);
for (const size of [16, 32, 128, 256, 512]) {
  if (size >= 128)
    await $`sips -z ${size} ${size} ${master} --out ${join(iconset, `icon_${size}x${size}.png`)}`.quiet();
  if (size < 512)
    await $`sips -z ${size * 2} ${size * 2} ${master} --out ${join(iconset, `icon_${size}x${size}@2x.png`)}`.quiet();
}
await $`iconutil -c icns -o ${icnsFile} ${iconset}`;
await rm(join(iconset, ".."), { recursive: true });

console.log(
  `wrote ${icons.map((i) => `public/icons/${i.file}`).join(", ")}, packaging/macos/app/AppIcon.icns`,
);
