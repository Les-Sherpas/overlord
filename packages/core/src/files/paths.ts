/**
 * The file paths a session writes: what counts as one, and a remark plugin that makes each in its plain text a link for
 * `Markdown` to draw once overlordd says it may be opened (`POST /api/files/resolve`).
 */

/** The scheme the plugin's links carry, so `Markdown` tells them from a link the session wrote. */
export const FILE_SCHEME = "overlord-file:";

/** Opening and closing characters a path in prose is wrapped in, never part of it. */
const LEADING = /^[("'`[<{]+/u;
const TRAILING = /[)"'`\]>},;!?]+$|[.:]+$/u;
/** A path's last segment names a file: it has an extension. */
const NAMED = /\.[A-Za-z0-9]+$/u;
/** The characters a path is made of. */
const PATH = /^[\w.@+~/-]+(?::\d+(?::\d+)?)?$/u;

/** `word` with its wrapping punctuation stripped, the `:line` kept. */
export function bare(word: string): string {
  let core = word.replace(LEADING, "");
  // Strip trailing punctuation, but not the digits of a `:line`.
  for (;;) {
    const next = core.replace(TRAILING, "");
    if (next === core) {
      break;
    }
    core = next;
  }
  return core;
}

/**
 * Whether `token` (already bare) reads as a file path: absolute (`/…`), from the home (`~/…`), explicitly relative
 * (`./…`, `../…`), or a relative path whose last segment names a file (`src/a.ts`), each with an optional
 * `:line[:col]`. Never a URL, never `and/or`, `1/2` or `v1.2/3`.
 */
export function isPathCandidate(token: string): boolean {
  if (token.includes("://") || token.startsWith("//") || !PATH.test(token)) {
    return false;
  }
  const path = token.replace(/:\d+(?::\d+)?$/u, "");
  if (path.startsWith("~/") || path.startsWith("./") || path.startsWith("../")) {
    return path.length > path.indexOf("/") + 1;
  }
  if (path.startsWith("/")) {
    return path.length > 1;
  }
  return path.includes("/") && NAMED.test(path) && /[A-Za-z]/u.test(path.split("/")[0] ?? "");
}

/** The distinct path candidates in `text` (a session's markdown), in order of first appearance, at most 50. */
export function pathCandidates(text: string): string[] {
  const seen = new Set<string>();
  for (const word of text.split(/\s+/u)) {
    const token = bare(word);
    if (token !== "" && isPathCandidate(token)) {
      seen.add(token);
    }
  }
  return [...seen].slice(0, 50);
}

type MdNode = {
  type: string;
  value?: string;
  url?: string;
  children?: MdNode[];
};

/** `value` cut at each path candidate: plain text pieces and link nodes for the candidates. */
function split(value: string): MdNode[] {
  const out: MdNode[] = [];
  let text = "";
  for (const piece of value.split(/(\s+)/u)) {
    const token = bare(piece);
    if (token === "" || !isPathCandidate(token)) {
      text += piece;
      continue;
    }
    const at = piece.indexOf(token);
    text += piece.slice(0, at);
    if (text !== "") {
      out.push({ type: "text", value: text });
    }
    out.push({
      children: [{ type: "text", value: token }],
      type: "link",
      url: `${FILE_SCHEME}${encodeURIComponent(token)}`,
    });
    text = piece.slice(at + token.length);
  }
  if (text !== "") {
    out.push({ type: "text", value: text });
  }
  return out;
}

/** Text nodes whose words may become links: not inside a link (the session's own) or a heading's anchor. */
function walk(node: MdNode): void {
  if (node.children === undefined || node.type === "link" || node.type === "linkReference") {
    return;
  }
  node.children = node.children.flatMap((child) => {
    if (child.type === "text" && child.value !== undefined) {
      return split(child.value);
    }
    walk(child);
    return [child];
  });
}

/** The remark plugin: each path candidate in plain text becomes a `FILE_SCHEME` link. */
export function remarkFilePaths() {
  return (tree: MdNode): void => walk(tree);
}

/** The raw path a `FILE_SCHEME` link names; null for any other URL. */
export function fileOfUrl(url: string): string | null {
  if (!url.startsWith(FILE_SCHEME)) {
    return null;
  }
  try {
    return decodeURIComponent(url.slice(FILE_SCHEME.length));
  } catch {
    return null;
  }
}

/** Where a URL in a Markdown file leads: a heading of the file itself, or another file on the host. */
export type DocTarget =
  | { readonly kind: "fragment"; readonly id: string }
  | { readonly kind: "file"; readonly path: string };

/** `text` percent-decoded; as it is when it does not decode (a name with a bare `%`). */
function decoded(text: string): string {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

/** A picture, by its file name's extension: what the panel can draw. */
export function isPicturePath(path: string): boolean {
  return /\.(?:png|jpe?g|gif|webp)$/iu.test(path);
}

/**
 * Where `url`, written in a Markdown file whose folder is `dir`, leads: `#id` a heading of the file, a relative path
 * (its query and fragment dropped, `.` and `..` resolved, never above `/`) a file. Null for a URL with a scheme, one
 * from the root (`/…`, `//…`), or one naming no path.
 */
export function docTarget(dir: string, url: string): DocTarget | null {
  if (url.startsWith("#")) {
    return { id: decoded(url.slice(1)), kind: "fragment" };
  }
  if (url.startsWith("/") || /^[a-z][a-z\d+.-]*:/iu.test(url)) {
    return null;
  }
  const end = url.search(/[?#]/u);
  const rel = decoded(end === -1 ? url : url.slice(0, end));
  if (rel === "") {
    return null;
  }
  const parts = dir.split("/");
  for (const part of rel.split("/")) {
    if (part === "..") {
      if (parts.length > 1) {
        parts.pop();
      }
    } else if (part !== "" && part !== ".") {
      parts.push(part);
    }
  }
  return { kind: "file", path: parts.join("/") || "/" };
}
