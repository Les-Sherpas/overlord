import type { AskAnswerBody } from "@overlord/api/asks/answer";
import { messageOf } from "@overlord/api/errors";
import type { TranscriptEntry } from "@overlord/api/events";
import { type Lens, type LensQuestion, lensesKey, lensQuery } from "@overlord/api/lenses/query";
import { answerAskOrThrow } from "@overlord/core/home/answerAsk";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
import { memo, useRef, useState } from "react";
import { useAgentationOn } from "@/features/agentation/useAgentationOn";
import { EgressAccess } from "@/features/egress/EgressAccess";
import { LensActions } from "@/features/lenses/LensActions";
import { LensFrame } from "@/features/lenses/LensFrame";
import { LensFullscreen, LensFullscreenButton } from "@/features/lenses/LensFullscreen";
import { LensGone, LensReadStatus } from "@/features/lenses/LiveLensFrame";
import { QuestionCard } from "@/features/questions/QuestionCard";
import { FLASH } from "./flash";
import { citeData, MessageActions } from "./MessageActions";
import { CHAT_TEXT } from "./text";

/**
 * A question's card in the chat: the same `QuestionCard` the Questions dock draws, answering through the same route
 * (`answerAskOrThrow`: `POST /api/asks/{row}/answer`; a dismissal is the same route's decline). The lens is read again
 * once the answer settles, so the card shows what was sent.
 */
function ChatQuestion({
  lens,
  question,
  project,
}: {
  readonly lens: Lens;
  readonly question: LensQuestion;
  readonly project: string;
}) {
  const queryClient = useQueryClient();
  const ask = { id: question.row, session: lens.session ?? "" };
  const send = useMutation({
    mutationFn: (body: AskAnswerBody) => answerAskOrThrow(ask, body),
    onSettled: () => queryClient.invalidateQueries({ queryKey: lensesKey(project) }),
  });
  return (
    <QuestionCard
      answer={question.answer}
      failure={send.error === null ? null : `Your answer didn't land: ${messageOf(send.error)}`}
      onDismiss={() => send.mutate({ cancelled: true })}
      onSend={(data) => send.mutate({ data })}
      pending={send.isPending}
      question={question.question}
      session={ask.session}
      state={question.state}
      urgent={question.urgent}
      hideTitle
      framed={false}
    />
  );
}

/**
 * A lens its session set in the chat (`lens_set`, placement chat), drawn in the flow with no card around it: its title as
 * a quiet line, its HTML in the frame on the chat's own theme and as tall as it is, then its controls (`LensActions`)
 * when it has any; a question lens kept from before questions left the chat (`lens.question`) is drawn natively as the
 * `QuestionCard` instead, no frame. The lens is read live by id, so setting it again redraws it in place; an earlier entry of the same id (`revised`) keeps only
 * its title and says it was replaced, the newest entry holding the lens. A lens removed since says so.
 */
export const LensMessage = memo(function LensMessage({
  entry,
  project,
  revised,
  session,
}: {
  readonly entry: TranscriptEntry & { readonly lens: NonNullable<TranscriptEntry["lens"]> };
  readonly project: string;
  readonly revised: boolean;
  readonly session: string;
}) {
  const { id, title } = entry.lens;
  const read = useQuery({ ...lensQuery(project, id), enabled: !revised });
  const lens = read.data;
  const annotate = useAgentationOn(project);
  const [full, setFull] = useState(false);
  const opener = useRef<HTMLButtonElement>(null);
  const heading = revised ? title : (lens?.title ?? title);
  const source = { at: entry.at ?? null, author: session, key: entry.key ?? null };
  return (
    <article
      aria-label={`Lens: ${heading}`}
      className={cn(
        "group/said group/msg relative flex min-w-0 flex-col gap-1.5 [overflow-wrap:anywhere]",
        CHAT_TEXT,
        FLASH,
      )}
      data-lens={id}
      data-reply=""
      {...citeData(source)}
    >
      {/* The row's actions float over its top-right corner (`MessageActions`): the full-screen button sits left of them. */}
      <header className="flex items-center gap-2 pr-24">
        <h3
          className="min-w-0 flex-1 font-medium text-muted-foreground text-pretty"
          data-cite-text=""
        >
          {heading}
        </h3>
        {revised ? (
          <span className="shrink-0 text-(length:--chat-meta) text-muted-foreground">Replaced</span>
        ) : null}
        {revised || lens === undefined || lens === null || lens.question !== null ? null : (
          <LensFullscreenButton onClick={() => setFull(true)} ref={opener} title={heading} />
        )}
      </header>
      {revised ? null : lens === undefined ? (
        <LensReadStatus failed={read.isError} onRetry={() => void read.refetch()} />
      ) : lens === null ? (
        <LensGone className="text-(length:--chat-meta) text-muted-foreground" />
      ) : (
        <>
          {lens.question === null ? (
            <>
              <LensFrame
                annotate={annotate}
                host="chat"
                lens={lens}
                onOpen={() => setFull(true)}
                project={project}
              />
              {lens.actions.length === 0 ? null : (
                <LensActions key={JSON.stringify(lens.actions)} lens={lens} project={project} />
              )}
              <LensFullscreen
                finalFocus={opener}
                onOpenChange={setFull}
                open={full}
                title={heading}
              >
                <LensFrame
                  host="fullscreen"
                  lens={lens}
                  onEscape={() => setFull(false)}
                  project={project}
                />
              </LensFullscreen>
            </>
          ) : (
            <ChatQuestion lens={lens} project={project} question={lens.question} />
          )}
          <EgressAccess owner={`lens:${id}`} project={project} />
        </>
      )}
      <MessageActions
        buttonClassName="bg-card shadow-xs"
        className="absolute -top-2 right-0"
        excerpt={heading}
        lensId={id}
        session={session}
        source={source}
      />
    </article>
  );
});
