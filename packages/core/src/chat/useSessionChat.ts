import { sessionStatusQuery } from "@overlord/api/chat/query";
import { useChatWrites } from "@overlord/api/chat/writes";
import type { AskJson, PromptBody } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery } from "@tanstack/react-query";
import { useCallback, useMemo, useState } from "react";
import { sessionNodes } from "../node/sessionNode";
import { queuedKeys } from "../notes/noteCitation";
import { chatProfile, profileWord, sessionState } from "../sessions/status";
import { unplacedAsks } from "./answers";
import { type Citation, type PendingCitation, withCited } from "./cite";
import { liveEntries } from "./fold";
import { notReady } from "./notReady";
import { echoes } from "./outbox";
import type { TranscriptDepths } from "./transcriptDepth";
import { useComposerPrediction } from "./useComposerPrediction";
import { useSessionEvents } from "./useSessionEvents";

const NO_ASKS: readonly AskJson[] = [];

/**
 * Everything a chat with `session` shows and does, but its markup: the conversation (`useSessionEvents`), the session's
 * status and its snapshot, what the next message cites, and the writes (prompt, resend, abort, compact, new conversation, queued
 * deliver and remove) with the outbox that draws a sent message before the agent echoes it. `predictions` is the user's
 * choice to see omp's proposed next message (Settings → Reading): off, omp is never asked for one. `depths` keeps how far
 * back the user loaded each conversation; a new conversation forgets it.
 */
export function useSessionChat(
  session: string,
  project: string,
  { depths, predictions }: { readonly depths: TranscriptDepths; readonly predictions: boolean },
) {
  const writes = useChatWrites(session, project);
  // What the next message cites; another session's chat starts with none.
  const [cited, setCited] = useState<readonly PendingCitation[]>([]);
  const [citedFor, setCitedFor] = useState(session);
  if (citedFor !== session) {
    setCitedFor(session);
    setCited([]);
  }
  const composerApi = useMemo(
    () => ({
      cite: (c: Citation, queueKey?: string) => setCited((now) => withCited(now, c, queueKey)),
    }),
    [],
  );
  // Rebuilt only when the set of queue keys changes, not on each comment typed under a citation.
  const keys = JSON.stringify(queuedKeys(cited));
  const citeChannel = useMemo(
    () => ({ cite: composerApi.cite, queued: new Set<string>(JSON.parse(keys) as string[]) }),
    [composerApi, keys],
  );
  const status = useQuery(sessionStatusQuery(session, project));
  const stopped = status.data === null || status.data?.running === false;
  const chat = useSessionEvents(
    session,
    project,
    depths,
    status.data === undefined ? undefined : !stopped,
  );
  const prediction = useComposerPrediction(session, project, {
    connected: chat.connected,
    enabled: predictions,
    state: chat.state,
  });
  // The snapshot every page reads under the same key: the workspace's words, and the session's state.
  const panel = useQuery(snapshotQuery(project));
  const { begin, dismiss, resend: markSending, sent, settle } = chat;
  const { prompt: post, startNew: postNew } = writes;
  const startNew = useCallback(() => {
    depths.forget(project, session);
    return postNew();
  }, [depths, project, session, postNew]);
  // The answer lands on the message the page drew, which shows a refusal with its retry: this never rejects.
  const postSent = useCallback(
    (cid: string, body: PromptBody) =>
      post(body).then(
        () => settle(cid, null),
        (thrown: unknown) => settle(cid, messageOf(thrown)),
      ),
    [post, settle],
  );
  // Stable across frames, so the composer redraws only when its own props change.
  const prompt = useCallback(
    (body: PromptBody) => (echoes(body.message) ? postSent(begin(body), body) : post(body)),
    [begin, post, postSent],
  );
  const resend = (cid: string) => {
    const again = sent.find((s) => s.cid === cid);
    if (again !== undefined) {
      markSending(cid);
      void postSent(cid, again.body);
    }
  };
  const inTranscript = useMemo(() => sent.filter((s) => s.queue === null), [sent]);
  const inQueue = useMemo(() => sent.filter((s) => s.queue !== null), [sent]);
  const words = panel.data?.vocab ?? {};
  // The process's own facts once read. A turn shows before the next snapshot when the stream tells it; with the stream down
  // (before it joins, or while it reconnects) the status's `working` is the process's fact, and the one to follow, so a
  // session in a turn never reads as waiting.
  const live =
    status.data === undefined || status.error !== null
      ? undefined
      : {
          busy: chat.connected ? chat.state.busy : status.data?.working === true,
          running: !stopped,
        };
  const sessionAsks = useMemo(
    () => (panel.data?.asks ?? NO_ASKS).filter((a) => a.session === session),
    [panel.data?.asks, session],
  );
  // The main session's asks are the Brief's band's; a stopped session answers none. Another session's chat draws the
  // ones its transcript holds as cards; the rest wait in the Brief and its state chip says so, once the transcript is
  // read so a card still coming is not taken for lost.
  const main = status.data?.main === true;
  const { loaded, state: chatState } = chat;
  const ownerAsks = useMemo(
    () =>
      main || stopped || !loaded
        ? NO_ASKS
        : unplacedAsks(sessionAsks, [
            ...chatState.entries,
            ...liveEntries(chatState).map((l) => l.entry),
          ]),
    [main, stopped, loaded, sessionAsks, chatState],
  );
  const state = panel.data === undefined ? null : sessionState(panel.data, session, live);
  return {
    abort: writes.abort,
    /**
     * A turn runs, by the state the header shows: the stream's while it is joined, else the process's own `working`. The
     * composer follows it, so a session in a turn offers steer and stop with the stream down too: both are plain POSTs
     * (`/prompt`, `/abort`, `/queued/deliver`) that read the agent's own state, not the stream.
     */
    busy: state?.status === "working" || chat.state.busy,
    chat,
    citeChannel,
    cited,
    compact: writes.compact,
    composerApi,
    deliver: writes.deliver,
    dismiss,
    /** The session's own asks, from the snapshot. */
    asks: sessionAsks,
    inQueue,
    inTranscript,
    /** Why the composer cannot send; null when it can. */
    notReady: notReady(session, status.data, status.error),
    /** The asks of this session its transcript draws no card for: they wait on the owner in the Brief. */
    ownerAsks,
    /** The node the session runs on, from the snapshot; null for a session this machine runs. */
    node: panel.data === undefined ? null : (sessionNodes(panel.data).get(session) ?? null),
    panel: panel.data,
    /** omp's proposed next message, for the composer's ghost text. */
    prediction,
    profile:
      status.data === undefined || status.data === null
        ? null
        : chatProfile(session, status.data, words),
    /** The session's profile in the workspace's words, every one named: what the status explanation says. */
    profileName:
      status.data === undefined || status.data === null ? null : profileWord(status.data, words),
    prompt,
    queued: chat.state.queue.steering.length + chat.state.queue.followUp.length,
    removeQueued: writes.removeQueued,
    resend,
    setCited,
    state,
    startNew,
    /** The session has no running process (known once its status is read). */
    stopped,
    words,
  };
}
