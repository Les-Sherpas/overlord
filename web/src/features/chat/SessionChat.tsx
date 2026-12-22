import type { PromptBody } from "@overlord/api/client/types.gen";
import { ComposerContext } from "@overlord/core/chat/cite";
import { useSessionChat } from "@overlord/core/chat/useSessionChat";
import { ticketLink } from "@overlord/core/panel/context";
import { word } from "@overlord/core/vocab";
import { useRouter } from "@tanstack/react-router";
import { CircleAlertIcon } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/atoms/Alert";
import { createPopoverHandle } from "@/components/atoms/Popover";
import { Tip } from "@/components/atoms/Tooltip";
import { PageHeader } from "@/components/organisms/PageHeader";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { NoPopUpOverChat } from "@/features/notify/PopUp";
import { useReading } from "@/features/reading/reading";
import { NodeBadge } from "@/features/sessions/NodeBadge";
import { focusingCite } from "@/lib/cite/composerFocus";
import { useIsMobile } from "@/lib/useIsMobile";
import { ChatNotices, ChatTitle, TerminalButton } from "./ChatHead";
import { Composer } from "./Composer";
import { ChatViewItems } from "./ComposerMenus";
import { useChatDetails } from "./details";
import { Queued } from "./Queued";
import { StateChip } from "./StateChip";
import { Stopped } from "./Stopped";
import { TaskLink } from "./TaskLink";
import { Transcript } from "./Transcript";
import { conversations, transcriptDepths } from "./transcriptDepths";

/**
 * A chat with any session of the workspace: its history, its live stream, and a composer to prompt, steer or abort it.
 * The page of `/sessions/$name`, and the home page's chat with the main session. Its `cite` is registered with the dock
 * while it is on screen, so an artifact can cite into this chat's composer. Between the thread and the composer sit only
 * the queue and the steering messages: what waits on the owner (asks, approvals, stalled sessions) is in the Brief
 * (DESIGN.md rule one).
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
    conversations,
    depths: transcriptDepths,
    predictions: useReading().suggest === "on",
  });
  // Every way of citing into this chat (its own Cite, the dashboard, notes, artifacts, plugins) ends in its composer's box.
  const focusingApi = useMemo(() => ({ cite: focusingCite(composerApi.cite) }), [composerApi]);
  const focusingChannel = useMemo(
    () => ({ ...citeChannel, cite: focusingCite(citeChannel.cite) }),
    [citeChannel],
  );
  // Outside the shell (a story, a test of the chat) there is no dock to cite into it.
  const dock = useDockOrNull();
  const registerCiteChannel = dock?.registerCiteChannel;
  const takeQueuedCites = dock?.takeQueuedCites;
  useEffect(() => {
    const unregister = registerCiteChannel?.(session, focusingChannel);
    // Notes cited from another page wait for this chat's composer.
    for (const { citation, queueKey } of takeQueuedCites?.(session) ?? []) {
      focusingChannel.cite(citation, queueKey);
    }
    return unregister;
  }, [registerCiteChannel, takeQueuedCites, session, focusingChannel]);
  const [details, setDetails] = useChatDetails();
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
  // The view's switches are rows of the composer's "…" door; a phone's head has no Terminal, so its row is there too.
  const view = useMemo(
    () => (
      <ChatViewItems
        details={details}
        onDetails={setDetails}
        project={project}
        session={session}
        terminal={phone}
      />
    ),
    [phone, details, setDetails, project, session],
  );
  // The state's popover, opened by the chip and, on a phone, by the title block too.
  const whyHandle = useMemo(() => createPopoverHandle<unknown>(), []);
  const isMain = session === dock?.main;
  const router = useRouter();
  // A session on a task: the task is one tap away, a link in the head and the way back on a phone.
  const task = isMain ? null : (state?.task ?? null);
  const notLive = chat.loaded && !chat.connected && !chat.unrecorded && !stopped;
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
        actions={phone ? undefined : <TerminalButton project={project} session={session} />}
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
          // The header's one line: the session's state on the left, the chat's own facts and its Terminal on the right.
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
                className="shrink text-xs @max-[46rem]:hidden"
                project={project}
                task={task}
              />
            )}
            {phone || node === null ? null : <NodeBadge className="max-w-48" node={node} />}
            {state === null || state.reason === null ? null : (
              <Tip text={state.reason}>
                <span className="min-w-0 truncate max-md:hidden">{state.reason}</span>
              </Tip>
            )}
            {/* A phone's head has room for the state alone: a queue shows over the box, a lost stream on the chip. */}
            {phone ? null : <ChatNotices notLive={notLive} queued={queued} />}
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
      <ComposerContext value={focusingApi}>
        <Transcript
          // A thread of its own: switching sessions opens the new one at its end, following it.
          key={session}
          session={session}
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
          place={{
            held: conversations.heldWindow(project, session),
            keep: (top) => conversations.keepScroll(project, session, top),
            top: () => conversations.scrollTop(project, session),
          }}
          project={project}
          resend={resend}
          sends={sends}
          sent={inTranscript}
          state={chat.state}
        />
        {/* Below the log, in the log's own column (`chat-column`): the composer's edges are the message text's. */}
        {/* Only the queue and the composer, nothing else (DESIGN.md rule one); `min-h-0`: the queue gives way before the thread does. */}
        <div className="chat-column flex min-h-0 min-w-0 flex-col gap-3">
          {/* A long queue scrolls in a third of the window: it never pushes the thread or the box off (rule one). */}
          <div
            className="flex min-w-0 flex-col empty:hidden max-h-[30dvh] overflow-y-auto"
            data-slot="chat-queue"
          >
            <Queued
              key={JSON.stringify([project, session])}
              deliver={deliver}
              dismiss={dismiss}
              listed={chat.listed}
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
