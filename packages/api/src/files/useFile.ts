import { useQuery } from "@tanstack/react-query";
import { platform } from "../platform";

/**
 * What the side panel reads of a file: its kind, size, whether the view is cut, and its bytes: a picture's as a blob,
 * a binary's none, the rest as text.
 */
export type OpenFile = {
  readonly kind: "markdown" | "code" | "text" | "json" | "image" | "binary";
  readonly size: number;
  readonly truncated: boolean;
  /** Within the server's download limit (older daemons do not advertise one). */
  readonly downloadable: boolean;
  /** Epoch ms; null when overlordd sent none. */
  readonly mtime: number | null;
  readonly text: string | null;
  readonly blob: Blob | null;
};

const KINDS: readonly OpenFile["kind"][] = ["markdown", "code", "text", "json", "image", "binary"];

/** `GET /api/files/read` for `path`, as a URL the browser can fetch or link; `download` asks for an attachment. */
export function fileUrl(path: string, download = false): string {
  const query = new URLSearchParams({ path, ...(download ? { download: "1" } : {}) });
  return `${platform().baseUrl}/api/files/read?${query.toString()}`;
}

function kindOf(value: string | null): OpenFile["kind"] {
  return KINDS.find((kind) => kind === value) ?? "binary";
}

/** The reason overlordd gave, else the status. */
async function refusal(res: Response): Promise<string> {
  try {
    const body: unknown = await res.json();
    if (
      typeof body === "object" &&
      body !== null &&
      "error" in body &&
      typeof body.error === "string"
    ) {
      return body.error;
    }
  } catch {
    // Not JSON: the status says enough.
  }
  return `HTTP ${res.status}`;
}

/** One read of `path` for the panel; a picture as a blob, a binary with no body, the rest as text. */
async function readFile(path: string, signal: AbortSignal): Promise<OpenFile> {
  const res = await fetch(fileUrl(path), { credentials: platform().credentials, signal });
  if (!res.ok) {
    throw new Error(await refusal(res));
  }
  const kind = kindOf(res.headers.get("x-overlord-kind"));
  const modified = res.headers.get("last-modified");
  const size = Number(res.headers.get("x-overlord-size") ?? 0);
  const limit = Number(res.headers.get("x-overlord-download-limit"));
  const meta = {
    downloadable: !(Number.isSafeInteger(limit) && limit > 0 && size > limit),
    kind,
    mtime: modified === null ? null : Date.parse(modified),
    size,
    truncated: res.headers.get("x-overlord-truncated") === "1",
  };
  if (kind === "image") {
    return { ...meta, blob: await res.blob(), text: null };
  }
  if (kind === "binary") {
    return { ...meta, blob: null, text: null };
  }
  return { ...meta, blob: null, text: await res.text() };
}

/** The file at `path` as the panel shows it; reread when the panel opens it again. Nothing read until `enabled`. */
export function useFile(path: string, enabled = true) {
  return useQuery({
    enabled,
    queryFn: ({ signal }) => readFile(path, signal),
    queryKey: ["file-read", path],
    retry: false,
    staleTime: 0,
  });
}
