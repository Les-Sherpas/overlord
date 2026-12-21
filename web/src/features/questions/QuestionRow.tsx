import type { AskJson } from "@overlord/api/client/types.gen";
import { askIsStale, excerpt } from "@overlord/core/questions/waiting";
import { cn } from "cn";
import { TerminalIcon } from "lucide-react";
import { Age } from "@/components/atoms/Age";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { useHeldFailure } from "@/features/readers/heldAnswers";
import { askKindLine, inlineChoices } from "./askKind";
import type { QuestionEntry } from "./questionEntries";
import type { HeldAnswers } from "./useHeldAnswers";

/** The colour of the line down a row's left edge: red for an urgent ask, amber for one that waited past a day. */
function barOf(ask: AskJson, now: number): "danger" | "warn" | null {
  if (ask.urgent !== null) {
    return "danger";
  }
  return askIsStale(ask, now) ? "warn" : null;
}

const BAR = { danger: "bg-destructive-core", warn: "bg-warn-core" } as const;

/**
 * The content of one Questions entry in the dock's list, inside the row `ReaderPush` draws (its open button, cursor and
 * chevron): who asks and since when, the question on up to two lines, then what kind of answer it takes ("Go · Not
 * now", "Choice · 3 options", "Multi · 4 decisions", "Form · 4 questions", "Triage · 3 of 7 answered"). A question's go
 * or choice of up to three options, or a plain form choice of two or three short options, that is neither urgent nor
 * stale is answered in the row with its own labels, under the 5 s Undo hold; an approval is never answered here. A
 * stale ask draws the amber bar and its age in warn, an urgent one the red bar; a failed send says so.
 */
export function QuestionRow({
  entry,
  now,
  project,
  answers,
}: {
  readonly entry: QuestionEntry;
  readonly now: number;
  readonly project: string;
  readonly answers: HeldAnswers;
}) {
  const failure = useHeldFailure("questions", entry.id);
  const ask = entry.kind === "ask" ? entry.ask : null;
  const bar = ask === null ? null : barOf(ask, now);
  const stale = entry.requested !== null && askIsStale({ created: entry.requested }, now);
  const choices = ask === null ? null : inlineChoices(ask, now);
  const short = excerpt(entry.item.title);
  return (
    <div className="flex min-w-0 flex-1 gap-2.5 text-left" data-bar={bar ?? undefined}>
      <span
        aria-hidden="true"
        className={cn(
          "w-1 shrink-0 self-stretch rounded-full",
          bar === null ? "bg-transparent" : BAR[bar],
        )}
      />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex items-baseline gap-2 text-xs text-muted-foreground">
          <span className="min-w-0 truncate font-medium text-foreground">{entry.asker}</span>
          <Age at={entry.requested} className="ml-auto" now={now} stale={stale} verb="asked" />
        </div>
        <p className="line-clamp-2 text-pretty break-words text-sm text-foreground">
          {entry.item.title}
        </p>
        {entry.kind !== "ask" ? (
          <p className="flex min-w-0 items-center gap-1.5 text-xs text-muted-foreground">
            <TerminalIcon aria-hidden="true" className="size-3 shrink-0" />
            <code className="min-w-0 truncate font-mono">{entry.card.command}</code>
          </p>
        ) : choices === null ? (
          <p className="text-xs text-muted-foreground">
            {askKindLine(entry.ask, project)}
            {entry.ask.urgent === null ? null : (
              <>
                {" · "}
                <span className="font-semibold text-destructive">urgent</span>
              </>
            )}
          </p>
        ) : (
          <div className="flex flex-wrap items-center gap-1.5">
            {choices.map((choice) => (
              <Button
                aria-label={`${choice.label}: ${short}`}
                key={choice.label}
                onClick={() =>
                  answers.answer(entry.ask, `Answered ${entry.ask.session}: ${choice.label}`, {
                    data: choice.data,
                    ...(entry.ask.call == null ? {} : { lines: choice.lines }),
                  })
                }
                size="inline"
                type="button"
                variant="outline"
              >
                {choice.label}
              </Button>
            ))}
          </div>
        )}
        {failure === null ? null : (
          <ErrorLine className="text-pretty" size="xs">
            {`Your answer didn't land: ${failure}`}
          </ErrorLine>
        )}
      </div>
    </div>
  );
}
