import { sessionStatusQuery } from "@overlord/api/chat/query";
import { useChatWrites } from "@overlord/api/chat/writes";
import type { AskJson, PromptBody } from "@overlord/api/client/types.gen";
import { messageOf } from "@overlord/api/errors";
import { snapshotQuery } from "@overlord/api/snapshot";
import { useQuery } from "@tanstack/react-query";
import { useCallback, useMemo, useState } from "react";
import { queuedKeys } from "../brief/noteCitation";
import { sessionNodes } from "../node/sessionNode";
import { chatProfile, sessionState } from "../sessions/status";
import { type Citation, type PendingCitation, withCited } from "./cite";
import { notReady } from "./notReady";
import { echoes } from "./outbox";
import { useComposerPrediction } from "./useComposerPrediction";
import { useSessionEvents } from "./useSessionEvents";

const NO_ASKS: readonly AskJson[] = [];

/**
 * Everything a chat with `session` shows and does, but its markup: the conversation (`useSessionEvents`), the session's
 * status and its snapshot, what the next message cites, and the writes (prompt, resend, abort, compact, new conversation, queued
 * deliver and remove) with the outbox that draws a sent message before the agent echoes it. `predictions` is the user's
 * choice to see omp's proposed next message (Settings → Reading): off, omp is never asked for one.
 */
export function useSessionChat(
  session: string,
  project: string,
  { predictions }: { readonly predictions: boolean },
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
  const chat = useSessionEvents(session, project, status.data === undefined ? undefined : !stopped);
  const prediction = useComposerPrediction(session, project, {
    connected: chat.connected,
    enabled: predictions,
    state: chat.state,
  });
  // The snapshot every page reads under the same key: the workspace's words, and the session's state.
  const panel = useQuery(snapshotQuery(project));
  const { begin, dismiss, resend: markSending, sent, settle } = chat;
  const { prompt: post } = writes;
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
  // The process's own facts once read: a turn shows before the next snapshot, a stopped process at once.
  const live =
    status.data === undefined || status.error !== null
      ? undefined
      : { busy: chat.state.busy, running: !stopped };
  const sessionAsks = useMemo(
    () => (panel.data?.asks ?? NO_ASKS).filter((a) => a.session === session),
    [panel.data?.asks, session],
  );
  return {
    abort: writes.abort,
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
    /** The node the session runs on, from the snapshot; null for a session this machine runs. */
    node: panel.data === undefined ? null : (sessionNodes(panel.data).get(session) ?? null),
    panel: panel.data,
    /** omp's proposed next message, for the composer's ghost text. */
    prediction,
    profile:
      status.data === undefined || status.data === null
        ? null
        : chatProfile(session, status.data, words),
    prompt,
    queued: chat.state.queue.steering.length + chat.state.queue.followUp.length,
    removeQueued: writes.removeQueued,
    resend,
    setCited,
    state: panel.data === undefined ? null : sessionState(panel.data, session, live),
    startNew: writes.startNew,
    /** The session has no running process (known once its status is read). */
    stopped,
    words,
  };
}
