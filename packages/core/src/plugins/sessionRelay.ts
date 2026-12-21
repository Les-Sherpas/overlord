/**
 * The host's `session-event` relay (README section 6, `transcript.read`): once a screen sends `follow`, the host joins the
 * session's own event stream (`GET /api/sessions/{id}/events`, the user's session) after the cursor of the screen's
 * `sessions.transcript` read and posts the session's conversation to the screen as `PluginSessionEvent`s.
 *
 * The stream sends a message already in the session file as an `entry` frame and a message still being written as
 * `agent` frames, so the relay folds every frame with the chat's own `fold` and posts each entry once: a persisted one
 * when its frame arrives, a streamed message's when its `message_end` does (a screen never sees a half-written one).
 * An entry is the `TranscriptEntryV1` of the contract, the field pick `TranscriptV1` makes on the server
 * (`crates/overlord/src/plugins/transcript.rs`). A reset ends the follow; streaming deltas are not relayed.
 */
import { joinSessionStream } from "@overlord/api/chat/transcript";
import type { PluginSessionEvent, TranscriptEntryV1 } from "@overlord/api/client/types.gen";
import type { SessionEventFrame, TranscriptEntry } from "@overlord/api/events";
import { fold, initial, liveEntries } from "../chat/fold";

/** `entry` as the plugin contract shows it. */
export function entryV1(entry: TranscriptEntry): TranscriptEntryV1 {
  return {
    at: entry.at,
    error: entry.error === true,
    from: entry.from ?? null,
    // A chat lens is the call that set it: a plugin reads it as the tool line it replaces; a compaction is a harness
    // record, read as the notice it draws as (`TranscriptRoleV1::from`).
    role: entry.role === "lens" ? "tool" : entry.role === "compaction" ? "notice" : entry.role,
    text: entry.text,
    tool: entry.call?.name ?? null,
  };
}

/** One followed session: `close` leaves its stream. */
export type Follow = { readonly close: () => void };

/**
 * The entries of a followed session that are final, each handed out once: what the chat's fold holds as persisted, and
 * the entries of the live messages whose end arrived. An entry has one identity, `<key>|<role>|<call id>|<n>` (n counts
 * the entries of one message that share the rest), whether it came live or later as an `entry` frame, so it is never
 * handed out twice.
 */
class FinalEntries {
  #chat = initial([]);
  readonly #ended = new Set<string>();
  readonly #handed = new Set<string>();

  /** The entries `frame` made final. */
  take(frame: SessionEventFrame, at: number): readonly TranscriptEntry[] {
    if (frame.event === "agent" && frame.data?.type === "message_end") {
      this.#ended.add(frame.data.messageId);
    }
    this.#chat = fold(this.#chat, frame, at);
    const persisted = this.#chat.entries;
    const streamed = liveEntries(this.#chat)
      .filter(({ messageId }) => this.#ended.has(messageId))
      .map(({ entry }) => entry);
    const fresh: TranscriptEntry[] = [];
    // Numbered apart: a persisted entry and the live one it replaces are the n-th of their kind in their own list.
    for (const list of [persisted, streamed]) {
      const counts = new Map<string, number>();
      for (const entry of list) {
        const base = `${entry.key ?? "notice"}|${entry.role}|${entry.call?.id ?? ""}`;
        const n = counts.get(base) ?? 0;
        counts.set(base, n + 1);
        const identity = `${base}|${n}`;
        if (!this.#handed.has(identity)) {
          this.#handed.add(identity);
          fresh.push(entry);
        }
      }
    }
    return fresh;
  }
}

/**
 * Follows `session` of workspace `project` from `after`, posting each event the contract relays with `post`. The follow
 * ends by itself on a reset or once the transport gives up (`reset` posted); a dropped connection the transport resumes
 * posts `live: false`, then `live: true` once it is back.
 */
export function followSession(follow: {
  readonly session: string;
  readonly project: string;
  readonly after: string;
  readonly post: (event: PluginSessionEvent) => void;
  /** The clock a folded frame is stamped with (epoch ms). */
  readonly now?: () => number;
}): Follow {
  const entries = new FinalEntries();
  const now = follow.now ?? Date.now;
  let ended = false;
  const end = (reason: string): void => {
    if (!ended) {
      ended = true;
      stream.close();
      follow.post({ reason, type: "reset" });
    }
  };
  const stream = joinSessionStream(follow.session, follow.project, follow.after, {
    onError: (closed) => {
      if (closed) {
        end("the session's stream closed");
      } else if (!ended) {
        follow.post({ live: false, type: "live" });
      }
    },
    onFrame: (frame) => {
      if (ended) {
        return;
      }
      if (frame.event === "overlord" && frame.data.type === "reset") {
        end(frame.data.reason);
        return;
      }
      for (const entry of entries.take(frame, now())) {
        follow.post({ entry: entryV1(entry), type: "entry" });
      }
    },
    onOpen: () => {
      if (!ended) {
        follow.post({ live: true, type: "live" });
      }
    },
  });
  return {
    close: () => {
      ended = true;
      stream.close();
    },
  };
}
