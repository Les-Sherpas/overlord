import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback } from "react";
import {
  postApiSessionsByIdModelMutation,
  postApiSessionsByIdThinkingMutation,
  postApiSessionsByIdTreeNavigateMutation,
} from "../client/@tanstack/react-query.gen";
import {
  postApiSessionsByIdAbort,
  postApiSessionsByIdCompact,
  postApiSessionsByIdNew,
  postApiSessionsByIdPrompt,
  postApiSessionsByIdQueuedDeliver,
  postApiSessionsByIdQueuedRemove,
} from "../client/sdk.gen";
import type {
  PostApiSessionsByIdTreeNavigateResponse,
  PromptBody,
  QueuedMessageBody,
} from "../client/types.gen";
import { snapshotQuery } from "../snapshot";
import {
  sessionLastRequestQuery,
  sessionModelsQuery,
  sessionStatusQuery,
  sessionThinkingQuery,
} from "./query";

/**
 * What every chat write runs once it settles: the session's status and the workspace's snapshot, refetched. A prompt,
 * steer, abort, model switch, thinking level or tree move all change one of them, and without this the header's
 * queued count and busy word lag the action until the next poll. Stable per session, so callbacks built on it are too.
 */
export function useChatSettled(session: string, project: string): () => Promise<void> {
  const queryClient = useQueryClient();
  return useCallback(
    () =>
      Promise.all([
        queryClient.invalidateQueries({ queryKey: sessionStatusQuery(session, project).queryKey }),
        queryClient.invalidateQueries({ queryKey: snapshotQuery(project).queryKey }),
      ]).then(() => undefined),
    [session, project, queryClient],
  );
}

/** The writes of one session's chat, each settled through `useChatSettled`; every one rejects when overlordd refuses. */
type ChatWrites = {
  /** `POST /prompt`: a message, or a steer while a turn runs. */
  readonly prompt: (body: PromptBody) => Promise<unknown>;
  /** `POST /abort`: stops the running turn. */
  readonly abort: () => Promise<unknown>;
  /** `POST /compact`: summarises the conversation, keeping what `instructions` names (none when empty). */
  readonly compact: (instructions: string) => Promise<unknown>;
  /** `POST /new`: the session's agent starts a new conversation in place; refused while a turn runs. */
  readonly startNew: () => Promise<unknown>;
  /** `POST /queued/deliver`: sends the queued `message` now. */
  readonly deliver: (message: string, queue: QueuedMessageBody["queue"]) => Promise<unknown>;
  /** `POST /queued/remove`: takes the queued `message` back out. */
  readonly removeQueued: (message: string, queue: QueuedMessageBody["queue"]) => Promise<unknown>;
};

/** The chat's writes for `session`, stable across renders so a memoised composer redraws only when its own props change. */
export function useChatWrites(session: string, project: string): ChatWrites {
  const settled = useChatSettled(session, project);
  const prompt = useCallback(
    (body: PromptBody) =>
      postApiSessionsByIdPrompt({
        body,
        path: { id: session },
        query: { project },
        throwOnError: true,
      }).finally(() => void settled()),
    [session, project, settled],
  );
  const abort = useCallback(
    () =>
      postApiSessionsByIdAbort({
        body: {},
        path: { id: session },
        query: { project },
        throwOnError: true,
      }).finally(() => void settled()),
    [session, project, settled],
  );
  const compact = useCallback(
    (instructions: string) =>
      postApiSessionsByIdCompact({
        body: instructions === "" ? {} : { customInstructions: instructions },
        path: { id: session },
        query: { project },
        throwOnError: true,
      }).finally(() => void settled()),
    [session, project, settled],
  );
  const startNew = useCallback(
    () =>
      postApiSessionsByIdNew({
        path: { id: session },
        query: { project },
        throwOnError: true,
      }).finally(() => void settled()),
    [session, project, settled],
  );
  const deliver = useCallback(
    (message: string, queue: QueuedMessageBody["queue"]) =>
      postApiSessionsByIdQueuedDeliver({
        body: { message, queue },
        path: { id: session },
        query: { project },
        throwOnError: true,
      }).finally(() => void settled()),
    [session, project, settled],
  );
  const removeQueued = useCallback(
    (message: string, queue: QueuedMessageBody["queue"]) =>
      postApiSessionsByIdQueuedRemove({
        body: { message, queue },
        path: { id: session },
        query: { project },
        throwOnError: true,
      }).finally(() => void settled()),
    [session, project, settled],
  );
  return { abort, compact, deliver, prompt, removeQueued, startNew };
}

/**
 * `POST /compact` for the footer's meter: only the session's status is refetched once it settles, the workspace's
 * snapshot is not (a compaction changes no other page), which is what the meter did before the writes moved here.
 */
export function useCompactSession(
  session: string,
  project: string,
): (instructions: string) => Promise<unknown> {
  const queryClient = useQueryClient();
  return useCallback(
    (instructions: string) =>
      postApiSessionsByIdCompact({
        body: instructions === "" ? {} : { customInstructions: instructions },
        path: { id: session },
        query: { project },
        throwOnError: true,
      }).finally(
        () =>
          void queryClient.invalidateQueries({
            queryKey: sessionStatusQuery(session, project).queryKey,
          }),
      ),
    [session, project, queryClient],
  );
}

/** The session's thinking levels, current level and live model (`GET /thinking`), shared by both pickers. */
export function useSessionThinking(session: string, project: string, enabled: boolean) {
  return useQuery({
    enabled,
    ...sessionThinkingQuery({ path: { id: session }, query: { project } }),
  });
}

/** The request Mimic logged last for the session's conversation; read only while `enabled`. */
export function useSessionLastRequest(session: string, project: string, enabled: boolean) {
  return useQuery({ enabled, ...sessionLastRequestQuery(session, project) });
}

/** `POST /thinking`: the session's level, the thinking read refetched once it is set. */
export function useSetThinking(session: string, project: string) {
  const queryClient = useQueryClient();
  const settled = useChatSettled(session, project);
  return useMutation({
    ...postApiSessionsByIdThinkingMutation(),
    onSettled: () => {
      void settled();
    },
    onSuccess: () =>
      queryClient.invalidateQueries({
        queryKey: sessionThinkingQuery({ path: { id: session }, query: { project } }).queryKey,
      }),
  });
}

/**
 * `POST /model`: switches the session to a model. Once it has, the picker's list (`listing`, the read it shows) and the
 * thinking read, which depends on the model, are refetched, then `onSwitched` runs.
 */
export function useSwitchModel(
  session: string,
  project: string,
  listing: Parameters<typeof sessionModelsQuery>[0],
  onSwitched: () => void,
) {
  const queryClient = useQueryClient();
  const settled = useChatSettled(session, project);
  return useMutation({
    ...postApiSessionsByIdModelMutation(),
    onSettled: () => {
      void settled();
    },
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: sessionModelsQuery(listing).queryKey });
      void queryClient.invalidateQueries({
        queryKey: sessionThinkingQuery({ path: { id: session }, query: { project } }).queryKey,
      });
      onSwitched();
    },
  });
}

/** `POST /tree/navigate`: moves the session to another point of its tree; `onNavigated` gets the answer. */
export function useNavigateTree(
  session: string,
  project: string,
  onNavigated: (answer: PostApiSessionsByIdTreeNavigateResponse) => void,
) {
  const settled = useChatSettled(session, project);
  return useMutation({
    ...postApiSessionsByIdTreeNavigateMutation(),
    onSettled: () => {
      void settled();
    },
    onSuccess: onNavigated,
  });
}
