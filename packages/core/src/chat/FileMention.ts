import { sessionFilesQuery } from "@overlord/api/chat/query";
import { messageOf } from "@overlord/api/errors";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { chatText } from "./chat.i18n";
import type { Suggestion } from "./suggestion";

/** What the `@` popup says when it has no rows: nothing matches, or the files could not be read. */
export type FileNotice = { readonly kind: "empty" | "error"; readonly text: string };

/** An entry of `GET /api/sessions/{id}/files` as a row: a folder's path ends in `/`, and choosing either inserts `@<path>`. */
export function fileSuggestion(path: string): Suggestion {
  return {
    chip: { kind: "file", path },
    insert: `@${path} `,
    key: path,
    label: `@${path}`,
    ...(path.endsWith("/") ? { detail: chatText("fileFolder") } : {}),
  };
}

/** What replaces an empty or failed list: the error's words, or that nothing matches `query`; null while rows show or load. */
export function fileNotice(
  query: string,
  read: { readonly error: unknown; readonly rows: number; readonly settled: boolean },
): FileNotice | null {
  if (read.error !== null) {
    return { kind: "error", text: chatText("fileListError", { reason: messageOf(read.error) }) };
  }
  if (!read.settled || read.rows > 0) {
    return null;
  }
  return {
    kind: "empty",
    text: query === "" ? chatText("fileNoFiles") : chatText("fileNoMatch", { query }),
  };
}

/**
 * The `@` completion for the path typed so far (`query`; null when no `@` word is being typed): the files and folders of
 * the session's working tree from `GET /api/sessions/{id}/files`, ranked by overlordd, and the notice shown when
 * there are none or the read failed.
 */
export function useFileMention(
  session: string,
  project: string,
  query: string | null,
  enabled: boolean,
): { readonly items: readonly Suggestion[]; readonly notice: FileNotice | null } {
  const read = { path: { id: session }, query: { project, q: query ?? "" } };
  const files = useQuery({
    enabled: enabled && query !== null,
    placeholderData: keepPreviousData,
    ...sessionFilesQuery(read),
  });
  if (query === null || !enabled) {
    return { items: [], notice: null };
  }
  const items = files.data?.files.map(fileSuggestion) ?? [];
  const notice = fileNotice(query, {
    error: files.error,
    rows: items.length,
    settled: files.data !== undefined && !files.isFetching,
  });
  return { items, notice };
}
