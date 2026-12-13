import type { PromptBody } from "@overlord/api/client/types.gen";
import { ComposerContext } from "@overlord/core/chat/cite";
import { useSessionChat } from "@overlord/core/chat/useSessionChat";
import { word } from "@overlord/core/vocab";
import { CircleAlertIcon, ListTreeIcon, ScrollTextIcon, SquareTerminalIcon } from "lucide-react";
import { type ReactNode, useCallback, useEffect, useMemo, useState } from "react";
import { usePanelActions } from "@/components/panel/actions";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Toggle } from "@/components/ui/toggle";
import { useIsMobile } from "@/components/ui/use-mobile";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { useReading } from "@/features/reading/reading";
import { NodeBadge } from "@/features/sessions/NodeBadge";
import { StatusBadge } from "@/features/sessions/StatusBadge";
import { PageHeader } from "@/features/shell/PageHeader";
import { useOpenTerminal } from "@/features/terminal/useOpenTerminal";
import { Composer } from "./Composer";
import { ChatViewItems } from "./ComposerMenus";
import { useChatDetails } from "./details";
import { NodeApprovals } from "./NodeApprovalCard";
import { NotLive } from "./NotLive";
import { NavigatorToggle } from "./navigator/NavigatorToggle";
import { Queued } from "./Queued";
import { Stopped } from "./Stopped";
import { Transcript } from "./Transcript";

/**
 * A chat with any session of the workspace: its history, its live stream, and a composer to prompt, steer or abort it.
 * The page of `/sessions/$name`, and the home page's chat with the main session. Its `cite` is registered with the dock
 * while it is on screen, so an artifact can cite into this chat's composer.
 */
export function SessionChat({
  session,
  project,
  needs,
}: {
  readonly session: string;
  readonly project: string;
  /** What blocks the owner, drawn over the queue and the composer, under the thumb (the home's on a phone). */
  readonly needs?: ReactNode;
}) {
  const {
    abort,
    asks,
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
    panel,
    profile,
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
  } = useSessionChat(session, project, { predictions: useReading().suggest === "on" });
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
  const openTerminal = useOpenTerminal(project);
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
  // On a phone the home's head names the main session as its tab does, by the vocabulary's word: a generated name cut
  // to a few letters would leave the owner unsure whom they write to. The box's placeholder still names it.
  const title =
    phone && session === dock?.main ? word(words, "main-session", { sentence: true }) : session;
  return (
    // `reading`: the chat's text, measure and paper, set by Settings → Reading (`index.css`).
    <div className="reading flex h-full min-w-0 flex-col gap-3">
      <PageHeader
        title={title}
        toolbar={
          // The header's one line: the session's state on the left, the chat's own facts and Details on the right.
          <div className="flex min-w-0 items-center gap-x-3 text-xs text-muted-foreground">
            {/* Announced as it changes: a screen reader hears the turn start and end. */}
            <span className="inline-flex shrink-0" role="status">
              {state === null ? null : <StatusBadge status={state.status} vocab={words} wordy />}
            </span>
            {profile === null ? null : <span className="shrink-0 max-lg:hidden">{profile}</span>}
            {node === null ? null : <NodeBadge className="max-w-48" node={node} />}
            {state === null || state.reason === null ? null : (
              <span className="min-w-0 truncate max-md:hidden" title={state.reason}>
                {state.reason}
              </span>
            )}
            <span className="ml-auto flex shrink-0 items-center gap-x-3">
              {queued > 0 ? <span className="tabular-nums">{queued} queued</span> : null}
              {!chat.loaded || chat.connected || chat.unrecorded || stopped ? null : <NotLive />}
              {phone ? null : (
                <>
                  <NavigatorToggle />
                  <Button
                    aria-label="Open a terminal"
                    className="text-muted-foreground"
                    onClick={() => void openTerminal(session === dock?.main ? {} : { session })}
                    size="header"
                    variant="outline"
                  >
                    <SquareTerminalIcon aria-hidden="true" />
                    Terminal
                  </Button>
                  {dock === null ? null : (
                    <Button
                      aria-label={`Open ${session}'s system prompt`}
                      className="text-muted-foreground"
                      onClick={() => dock.prompts.open(session)}
                      size="icon-header"
                      title="System prompt"
                      variant="outline"
                    >
                      <ScrollTextIcon aria-hidden="true" />
                    </Button>
                  )}
                  <Toggle
                    aria-label="Details"
                    className="text-muted-foreground"
                    onPressedChange={setDetails}
                    pressed={details}
                    size="header"
                    variant="outline"
                  >
                    <ListTreeIcon aria-hidden="true" />
                    Details
                  </Toggle>
                </>
              )}
            </span>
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
              : `Write to ${session} below to start the conversation.`
          }
          dismiss={dismiss}
          loading={!chat.loaded}
          project={project}
          resend={resend}
          sends={sends}
          sent={inTranscript}
          state={chat.state}
        />
        {/* Below the log: past the navigator's column, which runs down beside them (`--nav-reserve`, set by the navigator). */}
        <div className="flex min-w-0 flex-col gap-3 ps-(--nav-reserve,0px)">
          {needs}
          <NodeApprovals session={session} />
          <Queued
            deliver={deliver}
            dismiss={dismiss}
            inset
            queue={chat.state.queue}
            remove={removeQueued}
            resend={resend}
            unsent={inQueue}
          />
          <Composer
            key={session}
            abort={abort}
            session={session}
            busy={chat.state.busy}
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
