import type { ChatState } from "./fold";
import type { HeldWindow } from "./transcriptWindow";

/** Where the conversation the page holds sits in the session file, and the way to the part above it. */
export type Page = {
  /** The `before` that reads the page above; null once the page holds the file's first line. */
  readonly before: string | null;
  /** Lines of the session file above the first line held. */
  readonly above: number;
  /** Lines of the session file as last read. */
  readonly lines: number;
  /** Why the last join dropped what the page held (the session file was rewritten under it); null when it did not. */
  readonly dropped: string | null;
};

/** A conversation the page drew and left: drawn again at once on return, then read on from `cursor` only. */
export type HeldConversation = {
  readonly chat: ChatState;
  readonly page: Page;
  /** The transcript cursor after the last entry held: the return reads `after=<cursor>`. */
  readonly cursor: string;
};

/**
 * The conversations of the last few sessions the page showed, so going back to one (another page and back, another
 * session and back) draws it at once instead of reading it whole behind a skeleton, and where its log was scrolled.
 * Bounded: the least recently kept is dropped past `limit`. Lives as long as the page: a reload reads afresh.
 */
export type ConversationCache = {
  /** The conversation `session` of `project` held when the page left it; null when none is. */
  readonly conversation: (project: string, session: string) => HeldConversation | null;
  readonly keep: (project: string, session: string, held: HeldConversation) => void;
  /** The conversation was replaced (a new one, a rewind): the next visit reads it whole. */
  readonly forget: (project: string, session: string) => void;
  /** The log's scroll offset when the reader last moved it; null when it followed the end, or is unknown. */
  readonly scrollTop: (project: string, session: string) => number | null;
  readonly keepScroll: (project: string, session: string, top: number | null) => void;
  /**
   * The log's window as the last log of the conversation left it (`HeldWindow`): a log drawn again lays its undrawn rows
   * out as they were and opens on the row the reader read. The log fills the one it is handed.
   */
  readonly heldWindow: (project: string, session: string) => HeldWindow;
  /** Forgets every conversation: a test starts from a fresh page. */
  readonly clear: () => void;
};

function cacheKey(project: string, session: string): string {
  return JSON.stringify([project, session]);
}

/** Sets `key` in `map` as its most recent entry, dropping the oldest past `limit`. */
function setRecent<V>(map: Map<string, V>, key: string, value: V, limit: number): void {
  map.delete(key);
  map.set(key, value);
  for (const oldest of map.keys()) {
    if (map.size <= limit) {
      break;
    }
    map.delete(oldest);
  }
}

export function createConversationCache(limit: number): ConversationCache {
  const conversations = new Map<string, HeldConversation>();
  const scrolls = new Map<string, number | null>();
  const windows = new Map<string, HeldWindow>();
  return {
    clear: () => {
      conversations.clear();
      scrolls.clear();
      windows.clear();
    },
    conversation: (project, session) => conversations.get(cacheKey(project, session)) ?? null,
    forget: (project, session) => {
      const key = cacheKey(project, session);
      conversations.delete(key);
      scrolls.delete(key);
      windows.delete(key);
    },
    keep: (project, session, held) =>
      setRecent(conversations, cacheKey(project, session), held, limit),
    keepScroll: (project, session, top) =>
      setRecent(scrolls, cacheKey(project, session), top, limit),
    heldWindow: (project, session) => {
      const key = cacheKey(project, session);
      const held = windows.get(key) ?? { anchor: null, heights: new Map<string, number>() };
      setRecent(windows, key, held, limit);
      return held;
    },
    scrollTop: (project, session) => scrolls.get(cacheKey(project, session)) ?? null,
  };
}
