/**
 * `name` as a file name: letters, digits, spaces, dots, dashes and underscores; the extension from the bytes' type, or,
 * when the type is unknown (an object URL), the one the name already has.
 */
export function fileName(name: string, type: string): string {
  const base = name.replace(/[^A-Za-z0-9 ._-]+/gu, "").trim() || "image";
  if (type === "" && /\.(?:png|jpe?g|gif|webp|avif|svg|bmp)$/iu.test(base)) {
    return base;
  }
  const ext = /^image\/([a-z0-9]+)/u.exec(type)?.[1]?.replace("jpeg", "jpg") ?? "png";
  return `${base}.${ext}`;
}
