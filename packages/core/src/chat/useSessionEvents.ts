import { sessionThinkingQuery } from "@overlord/api/chat/query";
import { joinSessionStream, readTranscript } from "@overlord/api/chat/transcript";
import type { PromptBody, Transcript } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import type { SessionEventFrame, TranscriptEntry } from "@overlord/api/events";
import type { EventStream } from "@overlord/api/platform";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import type { ConversationCache, HeldConversation, Page } from "./conversationCache";
import { type ChatState, fold, initial, liveEntries, prepend, resync } from "./fold";
import {
  begin as addSent,
  carry,
  claim,
  dismiss as dropSent,
  EMPTY,
  type Outbox,
  retry as retrySent,
  type Sent,
  sentOf,
  settle as settleSent,
} from "./outbox";
import type { TranscriptDepths } from "./transcriptDepth";

/**
 * The conversation, what the user sent that it has not echoed yet, and where the conversation sits in its file. `shows`
 * names the session it is (`showsKey`): a render for another one opens that one before anything draws.
 */
type Session = {
  readonly shows: string;
  /** The transcript cursor after the last entry `chat` holds; null before the first read. */
  readonly cursor: string | null;
  readonly chat: ChatState;
  readonly outbox: Outbox;
  readonly page: Page;
};

type Action =
  /**
   * A transcript read: everything the page holds when it asked for its latest page or the file was rewritten under its
   * cursor, else what came after the cursor, drawn after what the page holds.
   */
  | {
      readonly type: "join";
      readonly read: Transcript;
      readonly append: boolean;
      /** Why what the page held was dropped: the file was rewritten under its cursor. */
      readonly dropped: string | null;
    }
  /** The page above what the page holds, drawn first. */
  | { readonly type: "earlier"; readonly read: Transcript }
  /** Another session: nothing of the last one stays; it starts from what the page held of it when it left, if anything. */
  | { readonly type: "open"; readonly shows: string; readonly held: HeldConversation | null }
  /** A frame, stamped as it arrived: the reducer reads no clock. */
  | { readonly type: "frame"; readonly frame: SessionEventFrame; readonly at: number }
  | { readonly type: "begin"; readonly sent: Sent }
  | { readonly type: "settle"; readonly cid: string; readonly error: string | null }
  | { readonly type: "retry" | "dismiss"; readonly cid: string };

const NO_PAGE: Page = { above: 0, before: null, dropped: null, lines: 0 };

function start({ shows, held }: { shows: string; held: HeldConversation | null }): Session {
  return {
    chat: held?.chat ?? initial([]),
    cursor: held?.cursor ?? null,
    outbox: EMPTY,
    page: held?.page ?? NO_PAGE,
    shows,
  };
}

function showsKey(project: string, session: string): string {
  return JSON.stringify([project, session]);
}

/** The entries of a read the page had not drawn: neither in its transcript nor streaming. */
function unseen(chat: ChatState, entries: readonly TranscriptEntry[]): TranscriptEntry[] {
  const live = new Set(liveEntries(chat).map(({ entry }) => entry.key));
  return entries.filter((e) => e.key !== null && !chat.origins.has(e.key) && !live.has(e.key));
}

function reduce(state: Session, action: Action): Session {
  switch (action.type) {
    case "open":
      return start(action);
    case "join": {
      const { read } = action;
      const outbox = carry(state.outbox, unseen(state.chat, read.entries));
      if (action.append) {
        return {
          ...state,
          chat: resync(state.chat, read.entries),
          cursor: read.next,
          outbox,
          page: { ...state.page, lines: read.lines },
        };
      }
      return {
        ...state,
        chat: initial(read.entries),
        cursor: read.next,
        outbox,
        page: {
          above: read.above,
          before: read.before,
          dropped: action.dropped,
          lines: read.lines,
        },
      };
    }
    case "earlier":
      return {
        ...state,
        chat: prepend(state.chat, action.read.entries),
        page: {
          ...state.page,
          above: action.read.above,
          before: action.read.before,
          dropped: null,
        },
      };
    case "frame":
      return {
        ...state,
        chat: fold(state.chat, action.frame, action.at),
        cursor: action.frame.event === "entry" ? action.frame.id : state.cursor,
        outbox: claim(state.outbox, action.frame),
      };
    case "begin":
      return { ...state, outbox: addSent(state.outbox, action.sent) };
    case "settle":
      return { ...state, outbox: settleSent(state.outbox, action.cid, action.error) };
    case "retry":
      return { ...state, outbox: retrySent(state.outbox, action.cid) };
    case "dismiss":
      return { ...state, outbox: dropSent(state.outbox, action.cid) };
  }
}

/**
 * Wait before joining again after a reset: overlordd ended the stream, the next read is a fresh one. Doubled for each
 * reset that ends a join within `RESET_STABLE_MS`, up to `RESET_REJOIN_MAX_MS`: a stream that resets at every join is
 * reread at a slowing pace, not in a loop.
 */
const RESET_REJOIN_MS = 500;
const RESET_REJOIN_MAX_MS = 15_000;
/** A join that lasted this long before its reset worked: the next reset waits `RESET_REJOIN_MS` again. */
const RESET_STABLE_MS = 10_000;
/** Wait before joining again after the transcript read failed or the stream closed for good (a session restarting). */
const FAILED_REJOIN_MS = 3_000;

/** How much of the conversation the page holds, and the way to the rest. */
export type History = {
  /** Lines of the session file above the first line held: 0 once the page holds its start. */
  readonly above: number;
  /** Lines of the session file. */
  readonly lines: number;
  /** A page above can be read. */
  readonly more: boolean;
  /** The page above is being read. */
  readonly loading: boolean;
  /** Why the page above could not be read; null when it was, or was not asked for. */
  readonly error: string | null;
  /** Why the conversation was read again from its latest page, dropping what was held above it; null when it was not. */
  readonly dropped: string | null;
};

/** A conversation the page holds whole: nothing above it, nothing being read. */
export const HELD_WHOLE: History = {
  above: 0,
  dropped: null,
  error: null,
  lines: 0,
  loading: false,
  more: false,
};

export type SessionEvents = {
  readonly state: ChatState;
  readonly history: History;
  /** Reads the page above what the page holds and draws it first. */
  readonly loadEarlier: () => void;
  /** What the user sent that the conversation has not echoed yet, in the order sent. */
  readonly sent: readonly Sent[];
  /** The sends the agent's queue lists now: their pictures, which its queue does not carry. */
  readonly listed: readonly Sent[];
  /** Draws `body` as sent, in flight; its id. */
  readonly begin: (body: PromptBody) => string;
  /** `cid`'s POST answered: taken, or refused for `error`. */
  readonly settle: (cid: string, error: string | null) => void;
  /** `cid` is in flight again. */
  readonly resend: (cid: string) => void;
  readonly dismiss: (cid: string) => void;
  /**
   * Why the transcript could not be read; null once it was. A dropped frame or a closed stream is not one, nor is a
   * session with no conversation recorded yet (`404`): that is an empty conversation, read again until it has one
   * (once it runs, when it is known not to).
   */
  readonly error: string | null;
  /** No conversation recorded for the session yet: nothing to stream until its first message. */
  readonly unrecorded: boolean;
  /** The transcript has been read, or answered as none recorded: before that, an empty `state` is not an empty conversation. */
  readonly loaded: boolean;
  readonly connected: boolean;
  /** Reads the conversation again from the branch the agent is on now: after a rewind moved it. */
  readonly reload: () => void;
};

/**
 * One session's conversation, kept live: the transcript's latest page read, then one event stream joined to it with
 * `after=<next>`, every frame folded through `fold`. A dropped connection resumes from the last event id (the transport
 * sends `Last-Event-ID`); a `reset`, or a stream that closed for good, reads what the session wrote after the last entry
 * the page holds and joins anew, so nothing drawn goes. Only a session file rewritten under that cursor, or a `reload`
 * after a rewind, reads the latest page again in place of what was held. `loadEarlier` reads the page above and keeps
 * how far back it reached in `depths`; every read of the latest page (a mount, another session and back, a reload)
 * reads pages above again until it holds that depth, unless the file was rewritten under what the page held.
 * Leaving a conversation (unmount, another session) keeps it in `conversations` with its cursor; coming back draws it
 * at once, loaded, and reads only what came after that cursor.
 * `running` is the session's process as its status reads (undefined until read): while it is known not to run, a failed
 * read or a lost stream waits for it to run again instead of retrying every few seconds.
 */
export function useSessionEvents(
  session: string,
  project: string,
  {
    conversations,
    depths,
  }: { readonly conversations: ConversationCache; readonly depths: TranscriptDepths },
  running?: boolean,
): SessionEvents {
  const queryClient = useQueryClient();
  const shows = showsKey(project, session);
  const [{ chat: state, cursor, outbox, page, shows: shown }, dispatch] = useReducer(
    reduce,
    { held: conversations.conversation(project, session), shows },
    start,
  );
  const [loaded, setLoaded] = useState(() => conversations.conversation(project, session) !== null);
  // Another session: open it in this render, so no frame draws the last one's conversation under the new name.
  if (shown !== shows) {
    const held = conversations.conversation(project, session);
    dispatch({ held, shows, type: "open" });
    setLoaded(held !== null);
  }
  /** The conversation as last committed, with the cursor after its last entry: what leaving it keeps. */
  const committed = useRef({ chat: state, cursor, page });
  useEffect(() => {
    committed.current = { chat: state, cursor, page };
  }, [state, cursor, page]);
  const sends = useRef(0);
  const begin = useCallback((body: PromptBody): string => {
    sends.current += 1;
    const cid = `sent-${sends.current}`;
    dispatch({ sent: sentOf(cid, body, Date.now()), type: "begin" });
    return cid;
  }, []);
  const settle = useCallback(
    (cid: string, error: string | null) => dispatch({ cid, error, type: "settle" }),
    [],
  );
  const resend = useCallback((cid: string) => dispatch({ cid, type: "retry" }), []);
  const dismiss = useCallback((cid: string) => dispatch({ cid, type: "dismiss" }), []);
  const [error, setError] = useState<string | null>(null);
  const [connected, setConnected] = useState(false);
  const [unrecorded, setUnrecorded] = useState(false);
  const runs = useRef(running);
  /** Joins again if the last attempt parked while the session did not run; set by the joining effect. */
  const wake = useRef<() => void>(() => undefined);
  const reloadNow = useRef<() => void>(() => undefined);
  const reload = useCallback(() => reloadNow.current(), []);
  const [earlierBusy, setEarlierBusy] = useState(false);
  const [earlierError, setEarlierError] = useState<string | null>(null);
  const earlierNow = useRef<(before: string) => void>(() => undefined);
  /** The `before` the page holds: what `loadEarlier` reads the page above from. */
  const before = useRef<string | null>(page.before);
  before.current = page.before;
  const loadEarlier = useCallback(() => {
    const cursor = before.current;
    if (cursor !== null) {
      earlierNow.current(cursor);
    }
  }, []);

  useEffect(() => {
    setConnected(false);
    setError(null);
    setUnrecorded(false);
    setEarlierBusy(false);
    setEarlierError(null);
    let source: EventStream | null = null;
    /**
     * The cursor after the last entry the page holds: the last `entry` frame's id, else the last read's `next`; null
     * until a read, and after a rewind, when the next read is the latest page again. It is always the cursor of the
     * conversation drawn, so a read `after` it appends to what is on screen. A conversation the page held when it left
     * starts at its cursor: the first read is only what came after it.
     */
    const kept = conversations.conversation(project, session);
    const drawn = committed.current;
    let held: string | null = kept?.cursor ?? null;
    const restoring =
      kept !== null &&
      (kept.cursor !== drawn.cursor || kept.chat !== drawn.chat || kept.page !== drawn.page);
    if (restoring) {
      // During a route remount the old chat can keep a newer snapshot after this one rendered. Restore that whole
      // snapshot before appending reads after its cursor, even when this chat already drew an earlier cached page.
      dispatch({ held: kept, shows: showsKey(project, session), type: "open" });
      setLoaded(true);
    }
    /** A rewind's read of the latest page is pending: what the page held no longer stands, and leaving forgets it. */
    let rewound = false;
    /** Reads that replaced what the page held: a page above read before the latest one no longer fits it. */
    let replaced = 0;
    /** The `replaced` count of the page above being read; null when none is. */
    let reading: number | null = null;
    /** Why a page above found the file rewritten under what the page holds: the next read says so. */
    let rewritten: string | null = null;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let stopped = false;
    let parked = false;
    /** Resets in a row that each ended their join within `RESET_STABLE_MS`, and when the current join opened. */
    let resets = 0;
    let joinedAt = 0;
    /** Joins begun: a read that answers after a newer join began is dropped. */
    let joins = 0;

    const close = (): void => {
      source?.close();
      source = null;
      setConnected(false);
      clearTimeout(timer);
    };

    const rejoin = (ms: number): void => {
      close();
      timer = setTimeout(() => void join(), ms);
    };

    /** After a failure: retry, unless the session is known not to run, which parks until it runs. */
    const retry = (): void => {
      if (runs.current === false) {
        close();
        parked = true;
      } else {
        rejoin(FAILED_REJOIN_MS);
      }
    };

    const join = async (): Promise<void> => {
      joins += 1;
      const mine = joins;
      const stale = (): boolean => stopped || mine !== joins;
      const after = held;
      let transcript: Transcript;
      try {
        const read = await readTranscript(session, project, after === null ? {} : { after });
        if (read === null) {
          if (!stale()) {
            setError(null);
            setUnrecorded(true);
            setLoaded(true);
            retry();
          }
          return;
        }
        transcript = read;
      } catch (thrown) {
        if (!stale()) {
          setError(messageOf(thrown));
          retry();
        }
        return;
      }
      if (stale()) {
        return;
      }
      rewound = false;
      setError(null);
      setUnrecorded(false);
      setLoaded(true);
      const append = after !== null && transcript.reset === null;
      const dropped = transcript.reset ?? rewritten;
      dispatch({ append, dropped, read: transcript, type: "join" });
      if (!append) {
        replaced += 1;
        reading = null;
        setEarlierBusy(false);
        setEarlierError(null);
        if (dropped === null) {
          restore(transcript);
        }
      }
      rewritten = null;
      held = transcript.next;
      joinedAt = Date.now();
      source = joinSessionStream(session, project, transcript.next, {
        onError: (closed) => {
          if (closed || runs.current === false) {
            retry();
          } else {
            setConnected(false);
          }
        },
        onFrame: (frame) => {
          if (stale()) {
            return;
          }
          if (frame.event === "agent" && frame.data?.type === "model_changed") {
            const scope = { path: { id: session }, query: { project } };
            void queryClient.invalidateQueries({
              queryKey: sessionThinkingQuery(scope).queryKey,
              exact: true,
            });
            return;
          }
          dispatch({ at: Date.now(), frame, type: "frame" });
          if (frame.event === "entry") {
            held = frame.id;
          }
          if (frame.event === "overlord" && frame.data.type === "reset") {
            resets = Date.now() - joinedAt < RESET_STABLE_MS ? resets + 1 : 1;
            rejoin(Math.min(RESET_REJOIN_MS * 2 ** (resets - 1), RESET_REJOIN_MAX_MS));
          }
        },
        onOpen: () => setConnected(true),
      });
    };

    wake.current = () => {
      if (parked) {
        parked = false;
        void join();
      }
    };
    reloadNow.current = () => {
      parked = false;
      resets = 0;
      held = null;
      rewound = true;
      rejoin(0);
    };
    /** Reads the page above `cursor`, draws it first and hands it to `then`; one read at a time for the page held. */
    const readAbove = (cursor: string, then: (read: Transcript) => void): void => {
      if (reading === replaced) {
        return;
      }
      reading = replaced;
      const mine = replaced;
      setEarlierBusy(true);
      setEarlierError(null);
      // A read that answers after the latest page was read again belongs to a page no longer held: dropped.
      const current = (): boolean => {
        if (stopped || mine !== replaced) {
          return false;
        }
        reading = null;
        setEarlierBusy(false);
        return true;
      };
      readTranscript(session, project, { before: cursor }).then(
        (read) => {
          if (!current() || read === null) {
            return;
          }
          if (read.reset === null) {
            dispatch({ read, type: "earlier" });
            then(read);
          } else {
            // The file was rewritten under what the page holds: read its latest page again.
            rewritten = read.reset;
            held = null;
            rejoin(0);
          }
        },
        (thrown: unknown) => {
          if (current()) {
            setEarlierError(messageOf(thrown));
          }
        },
      );
    };
    /** Reads pages above `read` until the page holds as far back as the user loaded this conversation. */
    const restore = (read: Transcript): void => {
      const depth = depths.depth(project, session);
      if (depth !== null && read.before !== null && read.above > depth) {
        readAbove(read.before, restore);
      }
    };
    earlierNow.current = (cursor: string) =>
      readAbove(cursor, (read) => depths.keep(project, session, read.above));
    void join();
    return () => {
      // A chat that leaves before it draws the cached snapshot must not replace it with what it first drew.
      const latest = committed.current;
      if (rewound) {
        conversations.forget(project, session);
      } else if (latest.cursor !== null && (!restoring || latest !== drawn)) {
        conversations.keep(project, session, {
          chat: latest.chat,
          cursor: latest.cursor,
          page: latest.page,
        });
      }
      stopped = true;
      wake.current = () => undefined;
      reloadNow.current = () => undefined;
      earlierNow.current = () => undefined;
      clearTimeout(timer);
      source?.close();
    };
  }, [session, project, depths, conversations, queryClient]);

  useEffect(() => {
    runs.current = running;
    if (running === true) {
      wake.current();
    }
  }, [running]);

  const history = useMemo(
    (): History => ({
      above: page.above,
      dropped: page.dropped,
      error: earlierError,
      lines: page.lines,
      loading: earlierBusy,
      more: page.before !== null,
    }),
    [page, earlierBusy, earlierError],
  );

  return {
    begin,
    connected,
    dismiss,
    error,
    history,
    loadEarlier,
    loaded,
    reload,
    resend,
    listed: outbox.listed,
    sent: outbox.sent,
    settle,
    state,
    unrecorded,
  };
}
