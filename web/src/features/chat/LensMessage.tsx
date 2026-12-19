import type { TranscriptEntry } from "@overlord/api/events";
import { type Lens, lensesKey, lensQuery } from "@overlord/api/lenses/query";
import { answerAskOrThrow } from "@overlord/core/home/answerAsk";
import { lensChoices, type QuickChoice } from "@overlord/core/home/needs";
import { refusedLine } from "@overlord/core/home/useQuickAnswer";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { cn } from "cn";
import { memo } from "react";
import { Button } from "@/components/atoms/Button";
import { useAgentationOn } from "@/features/agentation/useAgentationOn";
import { EgressAccess } from "@/features/egress/EgressAccess";
import { LensFrame } from "@/features/lenses/LensFrame";
import { LensGone } from "@/features/lenses/LiveLensFrame";
import { FLASH } from "./flash";
import { citeData, MessageActions } from "./MessageActions";
import { CHAT_TEXT } from "./text";

function variantOf(choice: QuickChoice): "default" | "destructive" | "outline" {
  if (choice.emphasis === "danger") {
    return "destructive";
  }
  return choice.emphasis === "default" ? "default" : "outline";
}

/**
 * A lens's buttons, drawn by the host under its frame. Open, each answers the session (`useQuickAnswer`, the path of a
 * question's row); answered, they stay as they were, disabled, and the one chosen is marked.
 */
function LensButtons({
  lens,
  project,
}: {
  readonly lens: Lens & { readonly ask: NonNullable<Lens["ask"]> };
  readonly project: string;
}) {
  const queryClient = useQueryClient();
  const { ask } = lens;
  const choices = lensChoices(lens.actions);
  // The reply is the Questions list's own (`answerAskOrThrow`: the same `POST /api/asks/{id}/answer`, the same body).
  const answer = useMutation({
    mutationFn: (choice: QuickChoice) =>
      answerAskOrThrow(
        { id: ask.row, session: lens.session ?? "" },
        { data: choice.data, lines: choice.lines },
      ),
    onSettled: () => queryClient.invalidateQueries({ queryKey: lensesKey(project) }),
  });
  const failure =
    answer.error === null || answer.variables === undefined
      ? null
      : refusedLine(answer.variables.label, answer.error);
  const open = ask.state === "open";
  const chosen = lens.actions.find((action) => action.id === ask.choice);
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
 * a quiet line, its HTML in the frame on the chat's own theme and as tall as it is, then its buttons, if it has any. The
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
          <LensFrame annotate={annotate} host="chat" lens={lens} project={project} />
          {lens.ask === null ? null : (
            <LensButtons lens={{ ...lens, ask: lens.ask }} project={project} />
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
