import { PAGE_SIZES } from "@overlord/api/todos";
import { z } from "zod";
import { fromToggle, viewSearch } from "../table/view";

/** A page number in the URL: a whole number from 1; anything else reads as the first page. */
const pageParam = z.coerce.number().int().min(1).optional().catch(undefined);

/** A page size in the URL: one the pager offers; anything else reads as the default. */
const sizeParam = z.coerce
  .number()
  .refine((n) => PAGE_SIZES.some((one) => one === n))
  .optional()
  .catch(undefined);

/** A filter's `investigating`, the name `in_progress` had before: an old bookmark reads as the state it meant. */
const RENAMED_STATE = /(?<=[:,])investigating(?=[,;]|$)/g;

/** The Inbox's search: the table's view, its page and its page size, and the open todo, so a filtered page is a bookmark. */
export const inboxSearch = viewSearch.extend({
  closed: z.literal(1).optional().catch(undefined),
  page: pageParam,
  size: sizeParam,
  todo: z.string().optional().catch(undefined),
});

/**
 * The search an old Inbox link goes on with, or null for a current one: one still carrying Show closed (`closed=1`)
 * goes on with the band filter that replaced it; one still filtering on `investigating` goes on with `in_progress`.
 */
export function currentInboxSearch<S extends z.infer<typeof inboxSearch>>(
  search: S,
): Omit<S, "closed"> | null {
  if (search.closed !== undefined) {
    return fromToggle(search, "closed");
  }
  if (search.f?.match(RENAMED_STATE)) {
    return { ...search, f: search.f.replace(RENAMED_STATE, "in_progress") };
  }
  return null;
}
