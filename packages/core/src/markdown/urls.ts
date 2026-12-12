import { FILE_SCHEME } from "../files/paths";

/**
 * Where on the host a picture the chat names by its place is, an absolute path or a `file://` URL: read through the
 * image route, which serves only pictures under overlord's roots. Null for any other URL: an outside image is never
 * fetched, since its URL could carry what the session read out to whoever serves it.
 */
export function hostPath(url: string): string | null {
  try {
    if (url.startsWith("file://")) {
      return decodeURIComponent(new URL(url).pathname);
    }
    if (url.startsWith("/") && !url.startsWith("//")) {
      return decodeURI(url);
    }
  } catch {
    return null;
  }
  return null;
}

/** Protocols a link or picture may name; a URL with none is relative to the page. */
const SAFE_PROTOCOL = /^(?:https?|ircs?|mailto|xmpp)$/iu;

/**
 * What streamdown's repair of a reply still streaming puts in a link or picture whose URL has not arrived yet
 * (`streamdown:incomplete-link`, `streamdown:incomplete-image`).
 */
export const INCOMPLETE = "streamdown:incomplete-";

/**
 * Any URL on a safe protocol or none (a colon past the first `/`, `?` or `#` is the path's, not a protocol's), else
 * none: `javascript:` and the like never reach a link. A `file://` image is kept for `hostPath` to map, and a path's
 * own link and the streaming repair's placeholders for `Anchor` and the picture to read.
 */
export function safeUrl(url: string, key: string): string {
  if (
    (key === "src" && url.startsWith("file://")) ||
    url.startsWith(FILE_SCHEME) ||
    url.startsWith(INCOMPLETE)
  ) {
    return url;
  }
  const colon = url.indexOf(":");
  const end = url.search(/[/?#]/u);
  return colon === -1 || (end !== -1 && colon > end) || SAFE_PROTOCOL.test(url.slice(0, colon))
    ? url
    : "";
}
