/**
 * `name` as a file name: letters, digits, spaces, dots, dashes and underscores. `null` leaves the extension to the
 * browser for an existing object URL, which already carries its own MIME type.
 */
export function fileName(name: string, type: string | null): string {
  const base = name.replace(/[^A-Za-z0-9 ._-]+/gu, "").trim() || "image";
  if (type === null || (type === "" && /\.(?:png|jpe?g|gif|webp|avif|svg|bmp)$/iu.test(base))) {
    return base;
  }
  const ext =
    /^image\/([a-z0-9]+)/iu.exec(type)?.[1]?.toLowerCase().replace("jpeg", "jpg") ?? "png";
  const dot = base.lastIndexOf(".");
  const suffix = dot < 0 ? "" : base.slice(dot + 1).toLowerCase();
  if (suffix === ext || (ext === "jpg" && suffix === "jpeg")) {
    return base;
  }
  return `${base}.${ext}`;
}
