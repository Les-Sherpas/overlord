import type { AskJson } from "@overlord/api/client/types.gen";
import { askSummary } from "@overlord/core/asks/parseForm";
import { useQuickAnswer } from "@overlord/core/home/useQuickAnswer";
import { AGE_STEP_MS, useNowEvery } from "@overlord/core/now";
import { usePanel } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { ChevronRightIcon, MessageCircleQuestionIcon } from "lucide-react";
import { SessionLink } from "@/components/panel/SessionLink";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { askRowText } from "./AskRow.i18n";
import { BAND_ROW } from "./NeedsBand";

function focusHeading(): void {
  document.querySelector<HTMLElement>("#page h1")?.focus();
}

/**
 * An ask's row: who asks, its first question, how long it waits, and its answers when one tap can send them. `named` false:
 * the page is the asking session's own, so its name is no link and says nothing new, and the question, which wraps over a
 * few lines under a finger, is itself the button that opens the ask in its dialog. `onAnswered` moves the focus once a
 * one-tap answer went: the row it was on leaves with the next snapshot; by default to the page's heading.
 */
export function AskRow({
  ask,
  first,
  named = true,
  onAnswered = focusHeading,
}: {
  readonly ask: AskJson;
  readonly first: boolean;
  readonly named?: boolean;
  readonly onAnswered?: () => void;
}) {
  const { answer, vocab } = usePanel();
  const now = useNowEvery(AGE_STEP_MS);
  const { choices, failure, send } = useQuickAnswer(ask, onAnswered);
  const answers = (
    <>
      {choices?.map((choice) => (
        <Button
          aria-label={askRowText("answerChoice", { choice: choice.label, session: ask.session })}
          key={choice.label}
          className="pointer-coarse:min-w-11"
          onClick={() => send(choice)}
          size="sm"
          variant="outline"
        >
          {choice.label}
        </Button>
      ))}
    </>
  );
  const problem =
    failure === null ? null : (
      // Under the buttons the thumb just pressed, in the band's own tone: a toast at the top centre is out of sight.
      <p className="basis-full text-xs font-medium text-pretty" role="alert">
        {failure}
      </p>
    );
  if (!named) {
    return (
      <li className="flex flex-col gap-1 py-1">
        {/* The question in full the owner needs before a tap sends an answer: a few lines, then the dialog. */}
        <button
          aria-haspopup="dialog"
          className="-mx-1.5 flex min-h-11 items-center gap-2 rounded-md px-1.5 py-1 text-left hover:bg-warn/10 focus-visible:outline-2 focus-visible:outline-ring"
          onClick={() => answer(ask)}
          type="button"
        >
          <span className="line-clamp-4 min-w-0 flex-1 text-pretty [overflow-wrap:anywhere]">
            {askSummary(ask.html)}
          </span>
          <ChevronRightIcon aria-hidden="true" className="size-4 shrink-0" />
        </button>
        <span className="flex flex-wrap items-center gap-1">
          {answers}
          {choices === null ? (
            <Button
              aria-label={askRowText("answerSession", { session: ask.session })}
              onClick={() => answer(ask)}
              size="sm"
              // i18n-ignore: button variants
              variant={first ? "default" : "ghost"}
            >
              {askRowText("answer")}
            </Button>
          ) : null}
          <span className="ml-auto text-2xs tabular-nums">{agoPast(ask.created, now)}</span>
        </span>
        {problem}
      </li>
    );
  }
  return (
    <li className={BAND_ROW}>
      <Badge variant="accent">
        <MessageCircleQuestionIcon aria-hidden="true" />
        {word(vocab, "ask", { sentence: true })}
      </Badge>
      <SessionLink
        session={ask.session}
        className="font-medium hover:underline pointer-coarse:inline-flex pointer-coarse:min-h-11 pointer-coarse:min-w-11 pointer-coarse:items-center pointer-coarse:justify-center"
      >
        {ask.session}
      </SessionLink>
      <span className="min-w-0 flex-1 basis-48 truncate">
        {/* Who asks, then what: the name and the question otherwise run together as one phrase. */}
        <span aria-hidden="true" className="text-muted-foreground">
          ·{" "}
        </span>
        {askSummary(ask.html)}
      </span>
      <span className="text-2xs tabular-nums">{agoPast(ask.created, now)}</span>
      <span className="flex flex-wrap items-center gap-1">
        {answers}
        <Button
          aria-label={askRowText(choices === null ? "answerSession" : "openAsk", {
            session: ask.session,
          })}
          onClick={() => answer(ask)}
          size="sm"
          // i18n-ignore: button variants
          variant={choices === null && first ? "default" : "ghost"}
        >
          {askRowText(choices === null ? "answer" : "open")}
        </Button>
      </span>
      {problem}
    </li>
  );
}
