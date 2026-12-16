import { PAGE_SIZES } from "@overlord/api/todos";
import { z } from "zod";
import { fromToggle, readView, viewSearch, writeView } from "../table/view";
import { INBOX_VIEW, withNeedsReply } from "./view";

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

/** The states the old Messages page filtered on (to answer, answered, ignored), which no todo state is named. */
const OLD_MESSAGE_STATES: readonly string[] = ["answer", "answered", "ignored"];

/** Whether a link's filters are the old Messages page's: a State filter on one of its states. */
function oldMessagesLink(f: string | undefined): boolean {
  const states = /(?:^|;)state:([^;]*)/u.exec(f ?? "")?.[1]?.split(",") ?? [];
  return states.some((s) => OLD_MESSAGE_STATES.includes(s));
}

/** The Messages page's search: the table's view, its page and its page size, and the open todo, so a filtered page is a bookmark. */
export const inboxSearch = viewSearch.extend({
  closed: z.literal(1).optional().catch(undefined),
  page: pageParam,
  size: sizeParam,
  todo: z.string().optional().catch(undefined),
});

/**
 * The search an old link goes on with, or null for a current one: one still carrying Show closed (`closed=1`)
 * goes on with the band filter that replaced it; one still filtering on `investigating` goes on with `in_progress`; one
 * from the old Messages page, filtering on its reply states, goes on with the Needs reply filter and its words.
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
  if (oldMessagesLink(search.f)) {
    return {
      ...search,
      ...writeView(withNeedsReply(readView(search, INBOX_VIEW), true), INBOX_VIEW),
    };
  }
  return null;
}
