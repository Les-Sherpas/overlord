import { z } from "zod";

/** A file opened in the dock: an absolute path and the line it names, null for none. */
export type OpenParam = { readonly file: string; readonly line: number | null };

/** The open file in a chat's search: `file` (an absolute path) and `line`. A bad value reads as none. */
export const fileSearch = z.object({
  file: z.string().min(1).optional().catch(undefined),
  line: z.coerce.number().int().positive().optional().catch(undefined),
});
type FileSearch = z.infer<typeof fileSearch>;

/** The search's open file; null when none. */
export function openOf(search: FileSearch): OpenParam | null {
  return search.file === undefined ? null : { file: search.file, line: search.line ?? null };
}

/** `open` as search params: both absent when it closes. */
export function searchOf(open: OpenParam | null): FileSearch {
  return { file: open?.file, line: open?.line ?? undefined };
}
