import type { TranscriptEntry } from "@overlord/api/events";
import type { AskAnswerBody } from "@overlord/api/asks/answer";
import { messageOf } from "@overlord/api/errors";
import { type Lens, type LensQuestion, lensesKey, lensQuery } from "@overlord/api/lenses/query";
import { answerAskOrThrow } from "@overlord/core/home/answerAsk";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
import { memo } from "react";
import { useAgentationOn } from "@/features/agentation/useAgentationOn";
import { EgressAccess } from "@/features/egress/EgressAccess";
import { LensFrame } from "@/features/lenses/LensFrame";
import { LensGone } from "@/features/lenses/LiveLensFrame";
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
    <div className="flex flex-col gap-1">
      <div className="flex flex-wrap items-center gap-1.5">
        {choices.map((choice, index) => {
          const action = lens.actions[index];
          const picked = !open && action?.id === ask.choice;
          return (
            <Button
              aria-pressed={open ? undefined : picked}
              disabled={!open || answer.isPending}
              key={action?.id ?? choice.label}
              onClick={() => answer.mutate(choice)}
              size="xs"
              variant={open || picked ? variantOf(choice) : "outline"}
            >
              {choice.label}
            </Button>
          );
        })}
      </div>
      {open ? null : (
        <p className="text-(length:--chat-meta) text-muted-foreground">
          {ask.state === "cancelled"
            ? "Dismissed without an answer"
            : `You chose "${chosen?.label ?? ask.choice ?? ""}"`}
        </p>
      )}
      {failure === null ? null : (
        <p className="text-(length:--chat-meta) text-destructive" role="alert">
          {failure}
        </p>
      )}
    </div>
  );
}

/**
 * A lens its session set in the chat (`lens_set`, placement chat), drawn in the flow with no card around it: its title as
 * a quiet line, its HTML in the frame on the chat's own theme and as tall as it is; a question (`lens.question`) is drawn natively as the
 * `QuestionCard` instead, no frame. The
 * lens is read live by id, so setting it again redraws it in place; an earlier entry of the same id (`revised`) keeps only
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
  const heading = lens?.title ?? title;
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
      <header className="flex items-baseline gap-2">
        <h3
          className="min-w-0 flex-1 font-medium text-muted-foreground text-pretty"
          data-cite-text=""
        >
          {heading}
        </h3>
        {revised ? (
          <span className="shrink-0 text-(length:--chat-meta) text-muted-foreground">Replaced</span>
        ) : null}
      </header>
      {revised || lens === undefined ? null : lens === null ? (
        <LensGone className="text-(length:--chat-meta) text-muted-foreground" />
      ) : (
        <>
          {lens.question === null ? (
            <LensFrame annotate={annotate} host="chat" lens={lens} project={project} />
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
