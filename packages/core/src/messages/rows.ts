import type { TodoListed } from "@overlord/api/client/types.gen";

/**
 * Where a message stands for the user: `answer` it still waits on a reply; `answered` it was handled (its todo is done,
 * or a reply the user sent through a follow-up went out); `ignored` it was set aside (noise, cancelled, stale).
 */
export type MessageState = "answer" | "answered" | "ignored";

/** The states in the order the page groups them. */
export const MESSAGE_STATES: readonly MessageState[] = ["answer", "answered", "ignored"];

export const MESSAGE_STATE_LABELS: Readonly<Record<MessageState, string>> = {
  answer: "To answer",
  answered: "Answered",
  ignored: "Ignored",
};

/** The follow-up kinds that carry a reply to the sender: once one is done, the message was answered. */
const REPLY_KINDS: readonly string[] = ["decision", "commitment", "done"];

/**
 * A message's state from the todo that holds it: answered once done or a reply went out; ignored once the server put it
 * in the closed band otherwise (noise, cancelled, stale, postponed, or a closed state a newer Vigie adds); else to answer.
 */
export function messageStateOf(
  todo: Pick<TodoListed, "state" | "followups" | "band">,
): MessageState {
  if (todo.state === "done") {
    return "answered";
  }
  if (todo.followups.some((f) => f.state === "done" && REPLY_KINDS.includes(f.kind))) {
    return "answered";
  }
  return todo.band === "closed" ? "ignored" : "answer";
}

/** One inbound message waiting on the user, as the Messages page draws it. */
export type MessageRow = {
  readonly id: string;
  readonly state: MessageState;
  readonly channel: string;
  readonly sender: string | null;
  /** The thread, DM or mailbox the message sits in: the citation's chat; null when the scan kept none. */
  readonly chat: string | null;
  readonly title: string;
  readonly excerpt: string;
  /** The message's own link (Slack permalink, Gmail thread); null when the scan kept none. */
  readonly link: string | null;
  /** When the message was sent, epoch seconds: the cited message's, else when the todo was recorded. */
  readonly sentTs: number;
  readonly unseen: boolean;
};

/** The text under a title, without the sender it often opens with ("Anna: …"), only when a separator follows the name. */
function excerptOf(todo: TodoListed, sender: string | null): string {
  if (sender === null || sender === "" || !todo.text.startsWith(sender)) {
    return todo.text;
  }
  const rest = todo.text.slice(sender.length);
  const separator = /^\s*[:·—-]\s*/u.exec(rest);
  return separator === null ? todo.text : rest.slice(separator[0].length);
}

/** A message's link only when it is http(s): a `javascript:` or `data:` permalink from a scout never becomes a link. */
export function webLink(url: string | null): string | null {
  return url !== null && /^https?:\/\//iu.test(url) ? url : null;
}

/** The row of one todo: its first cited message gives the sender, the thread and the link (another message's link only when it has none). */
export function messageRowOf(todo: TodoListed): MessageRow {
  const cited = todo.sources.find((s) => s.sender !== null) ?? todo.sources[0];
  const sender = cited?.sender === "" ? null : (cited?.sender ?? null);
  return {
    channel: cited?.channel ?? todo.channel,
    chat: cited?.chat ?? null,
    excerpt: excerptOf(todo, sender),
    id: todo.id,
    link:
      webLink(cited?.permalink ?? null) ??
      webLink(todo.sources.find((s) => webLink(s.permalink) !== null)?.permalink ?? null),
    sender,
    sentTs: todo.cited_ts ?? todo.created_ts,
    state: messageStateOf(todo),
    title: todo.title,
    unseen: todo.unseen,
  };
}

/** The page's rows: the to-answer ones first, each state oldest message first (the backlog a reader works down). */
export function messageRows(todos: readonly TodoListed[]): MessageRow[] {
  return todos
    .map(messageRowOf)
    .toSorted(
      (a, b) =>
        MESSAGE_STATES.indexOf(a.state) - MESSAGE_STATES.indexOf(b.state) ||
        a.sentTs - b.sentTs ||
        a.id.localeCompare(b.id),
    );
}
