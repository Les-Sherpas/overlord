import type { PromptBody } from "@overlord/api/client/types.gen";
import { ComposerContext } from "@overlord/core/chat/cite";
import { useSessionChat } from "@overlord/core/chat/useSessionChat";
import { ticketLink } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { useRouter } from "@tanstack/react-router";
import { CircleAlertIcon } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { PageHeader } from "@/components/page/PageHeader";
import { usePanelActions } from "@/components/panel/actions";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { createPopoverHandle } from "@/components/ui/popover";
import { useIsMobile } from "@/components/ui/use-mobile";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { NeedsYou } from "@/features/home/NeedsYou";
import { NoPopUpOverChat } from "@/features/notify/PopUp";
import { useReading } from "@/features/reading/reading";
import { NodeBadge } from "@/features/sessions/NodeBadge";
import { ChatActions, ChatTitle } from "./ChatHead";
import { Composer } from "./Composer";
import { ChatViewItems } from "./ComposerMenus";
import { useChatDetails } from "./details";
import { NodeApprovals } from "./NodeApprovalCard";
import { OwnerAsks } from "./OwnerAsks";
import { PendingDock } from "./PendingDock";
import { Queued } from "./Queued";
import { StateChip } from "./StateChip";
import { Stopped } from "./Stopped";
import { TaskLink } from "./TaskLink";
import { Transcript } from "./Transcript";
import { transcriptDepths } from "./transcriptDepths";
import { UserApprovals } from "./UserApprovalCard";
import { usePendingSummary } from "./usePendingSummary";

/**
 * A chat with any session of the workspace: its history, its live stream, and a composer to prompt, steer or abort it.
 * The page of `/sessions/$name`, and the home page's chat with the main session. Its `cite` is registered with the dock
 * while it is on screen, so an artifact can cite into this chat's composer. The main session's chat, on `/` and on
 * `/sessions/<main>` alike, holds the workspace's "Needs you" strip in its bar; another session's holds its own asks.
 */
export function SessionChat({
  session,
  project,
}: {
  readonly session: string;
  readonly project: string;
}) {
  const {
    abort,
    asks,
    busy,
    chat,
    citeChannel,
    cited,
    compact,
    composerApi,
    deliver,
    dismiss,
    inQueue,
    inTranscript,
    node,
    notReady,
    ownerAsks,
    panel,
    profile,
    profileName,
    prediction,
    prompt,
    queued,
    removeQueued,
    resend,
    setCited,
    startNew,
    state,
    stopped,
    words,
  } = useSessionChat(session, project, {
    depths: transcriptDepths,
    predictions: useReading().suggest === "on",
  });
  // Outside the shell (a story, a test of the chat) there is no dock to cite into it.
  const dock = useDockOrNull();
  const registerCiteChannel = dock?.registerCiteChannel;
  const takeQueuedCites = dock?.takeQueuedCites;
  useEffect(() => {
    const unregister = registerCiteChannel?.(session, citeChannel);
    // Notes cited from another page wait for this chat's composer.
    for (const { citation, queueKey } of takeQueuedCites?.(session) ?? []) {
      citeChannel.cite(citation, queueKey);
    }
    return unregister;
  }, [registerCiteChannel, takeQueuedCites, session, citeChannel]);
  const [details, setDetails] = useChatDetails();
  const act = usePanelActions(project);
  // Each message sent brings the transcript back to its end.
  const [sends, setSends] = useState(0);
  const send = useCallback(
    (body: PromptBody) => {
      setSends((n) => n + 1);
      return prompt(body);
    },
    [prompt],
  );
  const phone = useIsMobile();
  // A phone's head has room for the state alone: the view's switches are rows of the composer's "…" door there.
  const view = useMemo(
    () =>
      phone ? (
        <ChatViewItems
          details={details}
          onDetails={setDetails}
          project={project}
          session={session}
        />
      ) : undefined,
    [phone, details, setDetails, project, session],
  );
  // The state's popover, opened by the chip and, on a phone, by the title block too.
  const whyHandle = useMemo(() => createPopoverHandle<unknown>(), []);
  const isMain = session === dock?.main;
  const router = useRouter();
  // A session on a task: the task is one tap away, a link in the head and the way back on a phone.
  const task = isMain ? null : (state?.task ?? null);
  const notLive = chat.loaded && !chat.connected && !chat.unrecorded && !stopped;
  const pending = usePendingSummary({
    main: isMain,
    ownAsks: ownerAsks.length,
    project,
    session,
    vocab: words,
  });
  return (
    // `reading`: the chat's text, measure and paper, set by Settings → Reading (`index.css`).
    <div className="reading flex h-full min-w-0 flex-col gap-3">
      {isMain ? <NoPopUpOverChat /> : null}
      <PageHeader
        {...(phone && task !== null
          ? {
              back: {
                label: `Back to ${word(words, "ticket")} ${task.title}`,
                onBack: () => void router.navigate(ticketLink(task.slug, project)),
              },
            }
          : {})}
        // On a phone the toolbar is the state's one chip: the title takes the rest of the line.
        compactToolbar
        title={
          <ChatTitle
            main={isMain}
            phone={phone}
            session={session}
            task={task}
            whyHandle={whyHandle}
            words={words}
          />
        }
        toolbar={
          // The header's one line: the session's state on the left, the chat's own facts and Details on the right.
          <div className="flex min-w-0 md:@container items-center gap-x-3 text-xs text-muted-foreground">
            {/* Announced as it changes: a screen reader hears the turn start and end. */}
            <span className="inline-flex shrink-0" role="status">
              {state === null ? null : (
                <StateChip
                  handle={whyHandle}
                  notLive={notLive}
                  node={node}
                  roleTitle={profileName}
                  project={project}
                  state={state}
                  vocab={words}
                  waitsOnYou={ownerAsks.length > 0}
                />
              )}
            </span>
            {profile === null ? null : <span className="shrink-0 max-lg:hidden">{profile}</span>}
            {phone || task === null ? null : (
              <TaskLink
                className="shrink text-xs @max-[40rem]:hidden"
                project={project}
                task={task}
              />
            )}
            {phone || node === null ? null : <NodeBadge className="max-w-48" node={node} />}
            {state === null || state.reason === null ? null : (
              <span className="min-w-0 truncate max-md:hidden" title={state.reason}>
                {state.reason}
              </span>
            )}
            {/* A phone's head has room for the state alone: a queue shows over the box, a lost stream on the chip. */}
            {phone ? null : (
              <ChatActions
                details={details}
                notLive={notLive}
                onDetails={setDetails}
                project={project}
                queued={queued}
                session={session}
              />
            )}
          </div>
        }
      />
      {stopped ? <Stopped session={session} panel={panel} project={project} /> : null}
      {chat.error === null || stopped ? null : (
        <Alert variant="destructive">
          <CircleAlertIcon />
          <AlertTitle>The conversation didn't load</AlertTitle>
          <AlertDescription>
            <p>{chat.error}</p>
            <p>Trying again every few seconds.</p>
          </AlertDescription>
        </Alert>
      )}
      <ComposerContext value={composerApi}>
        <Transcript
          // A thread of its own: switching sessions opens the new one at its end, following it.
          key={session}
          act={act}
          session={session}
          asks={asks}
          details={details}
          empty={
            stopped
              ? `${session} isn't running, so it takes no message for now.`
              : isMain
                ? `Write to ${session} below to start the conversation.`
                : `Its work comes from the ${word(words, "main-session")}; a message you write below goes straight to ${session}.`
          }
          dismiss={dismiss}
          history={chat.history}
          loadEarlier={chat.loadEarlier}
          loading={!chat.loaded}
          project={project}
          resend={resend}
          sends={sends}
          sent={inTranscript}
          state={chat.state}
        />
        {/* Below the log, in the log's own column (`chat-column`): the composer's edges are the message text's. */}
        {/* `min-h-0`: what waits and the queue give way before the thread does (DESIGN.md rule one). */}
        <div className="chat-column flex min-h-0 min-w-0 flex-col gap-3">
          <PendingDock count={pending.count} line={pending.line}>
            {isMain || panel === undefined ? null : (
              <OwnerAsks all={panel.asks} asks={ownerAsks} project={project} vocab={words} />
            )}
            {isMain ? <NeedsYou className="" project={project} /> : null}
            <UserApprovals main={isMain} project={project} session={session} />
            <NodeApprovals session={session} />
          </PendingDock>
          {/* A long queue scrolls in a third of the window: it never pushes the thread or the box off (rule one). */}
          <div className="flex min-w-0 flex-col empty:hidden max-h-[30dvh] overflow-y-auto">
            <Queued
              deliver={deliver}
              dismiss={dismiss}
              queue={chat.state.queue}
              remove={removeQueued}
              resend={resend}
              unsent={inQueue}
            />
          </div>
          <Composer
            key={session}
            abort={abort}
            session={session}
            busy={busy}
            chat={chat.state}
            cited={cited}
            compact={compact}
            deliver={deliver}
            disabled={notReady}
            onRewound={chat.reload}
            prediction={prediction}
            project={project}
            prompt={send}
            setCited={setCited}
            startNew={startNew}
            stopped={stopped}
            ticket={state?.task?.slug ?? null}
            view={view}
          />
        </div>
      </ComposerContext>
    </div>
  );
}
