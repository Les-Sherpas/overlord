/** A URL path segment decoded; as it is when its escapes are malformed (a typed or pasted `/sessions/%ZZ`). */
export function decodeSegment(segment: string): string {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

/** The session whose chat `pathname` is (`/sessions/<name>`, decoded), or null on any other page. */
export function chatSessionOf(pathname: string): string | null {
  return pathname.startsWith("/sessions/")
    ? decodeSegment(pathname.slice("/sessions/".length))
    : null;
}
