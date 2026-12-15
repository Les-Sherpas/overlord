import type { AskJson } from "@overlord/api/client/types.gen";
import { askSummary } from "@overlord/core/asks/parseForm";
import { askIsStale, excerpt } from "@overlord/core/brief/lists";
import { useDismissAsks } from "@overlord/core/brief/useDismissAsks";
import { useQuickAnswer } from "@overlord/core/home/useQuickAnswer";
import { usePanel } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import { ChevronDownIcon, ChevronUpIcon, MessageCircleQuestionIcon, XIcon } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import { ROW_FOCUS } from "@/components/panel/Section";
import { AnimatedItem, AnimatedList } from "@/components/ui/animated-list";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { useHiddenRows } from "./useHiddenRows";

/** A button the band keeps quiet: no fill and no edge until hovered. */
const QUIET = "border-transparent bg-transparent";

/**
 * One of the main session's questions: the question on up to two lines, the whole row opening its ask; under it how long it
 * has waited and "Answer", or its one-tap answers; its × dismisses it unanswered.
 */
function Question({
  ask,
  now,
  busy,
  onDismiss,
}: {
  readonly ask: AskJson;
  readonly now: number;
  readonly busy: boolean;
  readonly onDismiss: () => void;
}) {
  const { answer } = usePanel();
  const { choices, failure, send } = useQuickAnswer(ask);
  const summary = askSummary(ask.html);
  const short = excerpt(summary);
  const age = agoPast(ask.created, now);
  const stale = askIsStale(ask, now);
  return (
    <AnimatedItem as="li" className="flex flex-col gap-1 px-1.5 py-1.5" itemKey={String(ask.id)}>
      <div className="flex items-start gap-0.5">
        <button
          className={`flex min-w-0 flex-1 flex-col gap-0.5 p-1.5 text-left hover:bg-muted disabled:opacity-50 ${ROW_FOCUS}`}
          disabled={busy}
          onClick={() => answer(ask)}
          title={summary}
          type="button"
        >
          <span className="line-clamp-2 text-sm break-words">{summary}</span>
          <span className="flex items-center gap-1.5 text-2xs text-muted-foreground">
            {age === "" ? null : (
              <span className={stale ? "font-semibold text-warn tabular-nums" : "tabular-nums"}>
                <span className="sr-only">asked </span>
                {age}
              </span>
            )}
            {choices === null ? (
              <>
                {age === "" ? null : <span aria-hidden="true">·</span>}
                <span>Answer</span>
              </>
            ) : null}
          </span>
        </button>
        <Button
          aria-label={`Dismiss: ${short}`}
          className={`mt-1 text-subtle-foreground hover:text-foreground pointer-coarse:size-11 ${QUIET}`}
          disabled={busy}
          onClick={onDismiss}
          size="icon-xs"
          title="Dismiss"
          variant="ghost"
        >
          <XIcon aria-hidden="true" />
        </Button>
      </div>
      {choices === null ? null : (
        <div className="flex flex-wrap items-center gap-1.5 px-1.5 pb-0.5">
          {choices.map((choice) => (
            <Button
              aria-label={`${choice.label}: ${short}`}
              disabled={busy}
              key={choice.label}
              onClick={() => send(choice)}
              size="xs"
              variant="outline"
            >
              {choice.label}
            </Button>
          ))}
        </div>
      )}
      {failure === null ? null : (
        <ErrorLine className="px-1.5 text-pretty" size="xs">
          {failure}
        </ErrorLine>
      )}
    </AnimatedItem>
  );
}

/** The hint at one end of the list while rows are hidden past it: their count, and a page's scroll on a tap. */
function Nudge({
  dir,
  hidden,
  onClick,
}: {
  readonly dir: -1 | 1;
  readonly hidden: number;
  readonly onClick: () => void;
}) {
  if (hidden === 0) {
    return null;
  }
  const Icon = dir < 0 ? ChevronUpIcon : ChevronDownIcon;
  return (
    // Pointer-only: a screen reader reads the whole list, and keyboard focus scrolls each row into view.
    <button
      aria-hidden="true"
      className={`absolute left-1/2 z-[1] inline-flex -translate-x-1/2 items-center gap-1 rounded-md border bg-card px-2 py-0.5 text-2xs text-muted-foreground shadow-xs hover:text-foreground ${
        dir < 0 ? "top-1.5" : "bottom-1.5"
      }`}
      onClick={onClick}
      tabIndex={-1}
      type="button"
    >
      <Icon aria-hidden="true" className="size-3" />
      {hidden} {dir < 0 ? "before" : "more"}
    </button>
  );
}

/**
 * The band's last line: Dismiss all, which asks once before it ends every question. The confirm holds the ids it was
 * opened on, so a question that arrives or settles meanwhile closes it; focus goes to Cancel as it opens, and back to
 * Dismiss all as it closes.
 */
function DismissAll({
  asks,
  busy,
  onConfirm,
}: {
  readonly asks: readonly AskJson[];
  readonly busy: boolean;
  readonly onConfirm: () => void;
}) {
  const ids = asks.map((a) => a.id).join(",");
  const [confirmingOn, setConfirmingOn] = useState<string | null>(null);
  const confirming = confirmingOn === ids;
  const cancel = useRef<HTMLButtonElement>(null);
  const ask = useRef<HTMLButtonElement>(null);
  const opened = useRef(false);
  useEffect(() => {
    if (confirming) {
      cancel.current?.focus();
    } else if (opened.current) {
      ask.current?.focus();
    }
    opened.current = confirming;
  }, [confirming]);
  return (
    <div className="flex h-8 items-center justify-end gap-1.5 border-t border-border-faint px-2 text-2xs text-muted-foreground pointer-coarse:h-auto pointer-coarse:py-1">
      {confirming ? (
        <>
          <span className="mr-auto pl-1 whitespace-nowrap" role="status">
            End all {asks.length} unanswered?
          </span>
          <Button
            onClick={() => {
              setConfirmingOn(null);
              onConfirm();
            }}
            size="xs"
            variant="destructive"
          >
            Dismiss {asks.length}
          </Button>
          <Button onClick={() => setConfirmingOn(null)} ref={cancel} size="xs" variant="outline">
            Cancel
          </Button>
        </>
      ) : (
        <Button
          className={`text-muted-foreground hover:text-foreground ${QUIET}`}
          disabled={busy}
          onClick={() => setConfirmingOn(ids)}
          ref={ask}
          size="xs"
          variant="ghost"
        >
          Dismiss all
        </Button>
      )}
    </div>
  );
}

/**
 * The main session's open questions under the Brief's title row, the oldest first: work waits on each until the user answers
 * or dismisses it. Past about four rows the list scrolls inside the card, "N before" and "N more" showing while rows are
 * hidden there. From two questions on, Dismiss all ends every one after a confirm. Drawn only while one is open.
 */
export function QuestionBand({
  asks,
  main,
  now,
}: {
  readonly asks: readonly AskJson[];
  readonly main: string;
  readonly now: number;
}) {
  const heading = useId();
  const list = useRef<HTMLUListElement>(null);
  const hidden = useHiddenRows(list, asks.map((a) => a.id).join(","));
  const { dismiss, dismissing } = useDismissAsks(main);
  if (asks.length === 0) {
    return null;
  }
  const oldest = agoPast(asks[0]?.created, now).replace(/ ago$/u, "");
  return (
    <section
      aria-labelledby={heading}
      className="shrink-0 overflow-hidden rounded-lg border bg-card"
    >
      <div className="flex items-center gap-2 border-b border-border-faint px-3 py-2">
        <h2 className="flex min-w-0 flex-1 items-center gap-2 text-xs font-semibold" id={heading}>
          <MessageCircleQuestionIcon aria-hidden="true" className="size-3.5 shrink-0 text-warn" />
          <span>
            {main} waits on <Count value={asks.length} /> {asks.length === 1 ? "answer" : "answers"}
          </span>
        </h2>
        {oldest === "" ? null : (
          <span className="shrink-0 rounded-sm bg-warn-soft px-1.5 text-2xs font-semibold text-warn tabular-nums">
            oldest {oldest}
          </span>
        )}
      </div>
      <div className="relative">
        <Nudge dir={-1} hidden={hidden.before} onClick={() => hidden.scrollBy(-1)} />
        <AnimatedList
          as="ul"
          className="relative flex max-h-88 flex-col divide-y divide-border-faint overflow-y-auto overscroll-contain"
          ref={list}
        >
          {asks.map((ask) => (
            <Question
              ask={ask}
              busy={dismissing.has(ask.id)}
              key={ask.id}
              now={now}
              onDismiss={() => dismiss([ask])}
            />
          ))}
        </AnimatedList>
        <Nudge dir={1} hidden={hidden.after} onClick={() => hidden.scrollBy(1)} />
      </div>
      {asks.length < 2 ? null : (
        <DismissAll
          asks={asks}
          busy={asks.some((a) => dismissing.has(a.id))}
          onConfirm={() => dismiss(asks)}
        />
      )}
    </section>
  );
}
