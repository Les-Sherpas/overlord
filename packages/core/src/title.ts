import type { Vocab } from "@overlord/api/vocab";
import { decodeSegment } from "./links";
import { titleText } from "./title.i18n";
import { word } from "./vocab";

type TitleKey = Parameters<typeof titleText>[0];

/** Each page's name, in the tab and in a screen reader's announcement of the page it landed on. */
const TITLES: readonly (readonly [RegExp, TitleKey | ((v: Vocab) => string)])[] = [
  [/^\/tasks/u, (v) => word(v, "ticket", { many: true, sentence: true })],
  [/^\/(messages|inbox)/u, "messages"],
  [/^\/notes/u, "notes"],
  [/^\/processes/u, "processes"],
  [/^\/browser/u, "browser"],
  [/^\/roles/u, (v) => word(v, "special-roles", { many: true, sentence: true })],
  [/^\/schedules/u, "schedules"],
  [/^\/settings/u, "settings"],
  [/^\/login/u, "signIn"],
  [/^\/setup/u, "setUp"],
  [/^\/artifact\//u, "artifact"],
  [/^\/$/u, "chat"],
];

/** A session's chat, named by the session: two open chats tell apart in the tab strip. */
const SESSION_CHAT = /^\/sessions\/([^/]+)/u;

/** The product's name, not the vocabulary's word for a workspace: it never changes with the workspace's words. */
const PRODUCT = "overlord";

function pageOf(pathname: string, vocab: Vocab): string {
  const session = SESSION_CHAT.exec(pathname)?.[1];
  if (session !== undefined) {
    return titleText("sessionChat", { session: decodeSegment(session) });
  }
  const page = TITLES.find(([pattern]) => pattern.test(pathname))?.[1] ?? "panel";
  return typeof page === "string" ? titleText(page) : page(vocab);
}

/**
 * `Inbox · <workspace> · overlord`: the workspace named once known, which the rail no longer shows; the work items'
 * page in the workspace's own word for them.
 */
export function titleOf(pathname: string, workspace: string | null, vocab: Vocab): string {
  return [pageOf(pathname, vocab), workspace, PRODUCT].filter((part) => part !== null).join(" · ");
}
