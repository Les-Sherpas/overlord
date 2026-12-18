import type { AskJson } from "@overlord/api/client/types.gen";
import type { DashboardItem } from "@overlord/core/dashboard/items";
import type { QuickChoice } from "@overlord/core/home/needs";
import { useQuickAnswer } from "@overlord/core/home/useQuickAnswer";
import { askIsStale, excerpt } from "@overlord/core/notes/lists";
import { useState } from "react";
import { Age } from "@/components/atoms/Age";
import { Button } from "@/components/atoms/Button";
import { Textarea } from "@/components/atoms/Textarea";
import { QuestionRowShell } from "@/components/molecules/QuestionRowShell";
import { AskForm, DeclineAsk } from "@/features/asks/AskForm";
import { ActionCard } from "@/features/chat/ActionCard";
import { CiteItem } from "@/features/dashboard/CiteItem";

/** A card's recommended action is the primary button, one that cannot be undone the destructive one. */
function variantOf(choice: QuickChoice): "default" | "destructive" | "outline" {
  if (choice.emphasis === "danger") {
    return "destructive";
  }
  return choice.emphasis === "default" ? "default" : "outline";
}

/**
 * An open ask, answered in its row and nowhere else. A card is drawn as the chat draws one (`ActionCard`: title and themed
 * body) with its buttons under it, a note and Decline. A plain choice of two or three short options is its one-tap
 * buttons; any other form is drawn in place (`AskForm`) with Send and Decline. Cite sits with the answers.
 */
export function AskAnswerRow({
  ask,
  asker,
  item,
  now,
  pointed,
}: {
  readonly ask: AskJson;
  readonly asker: string;
  readonly item: DashboardItem;
  readonly now: number;
  /** The list was opened at this ask: its row scrolls into view and its first control takes the focus. */
  readonly pointed: boolean;
}) {
  const { choices, decline, failure, send } = useQuickAnswer(ask);
  const [note, setNote] = useState("");
  const short = excerpt(item.title);
  const stale = askIsStale(ask, now);
  const answers =
    choices === null ? null : (
      <div className="flex flex-col gap-1.5">
        {ask.card === undefined ? null : (
          <Textarea
            aria-label={`Note (optional): ${short}`}
            className="min-h-14 text-sm"
            onChange={(event) => setNote(event.target.value)}
            placeholder="Note (optional)"
            value={note}
          />
        )}
        <div className="flex flex-wrap items-center gap-1.5">
          {choices.map((choice) => (
            <Button
              aria-label={`${choice.label}: ${short}`}
              key={choice.label}
              onClick={() => send(choice, note)}
              size="xs"
              variant={variantOf(choice)}
            >
              {choice.label}
            </Button>
          ))}
          <CiteItem item={item} />
          <span className="ml-auto">
            <DeclineAsk busy={false} declining={false} onDecline={decline} session={ask.session} />
          </span>
        </div>
      </div>
    );
  return (
    <QuestionRowShell
      age={<Age at={ask.created} now={now} stale={stale} verb="asked" />}
      asker={asker}
      bar={ask.urgent === null ? (stale ? "warn" : undefined) : "danger"}
      body={
        ask.card === undefined ? undefined : (
          <ActionCard card={ask.card} revised={false}>
            {answers}
          </ActionCard>
        )
      }
      failure={failure}
      note={ask.urgent === null ? undefined : <>Urgent: {ask.urgent}</>}
      pointed={pointed}
      summary={ask.card === undefined && choices !== null ? item.title : undefined}
    >
      {ask.card !== undefined ? null : choices === null ? (
        <>
          <AskForm ask={ask} />
          <CiteItem item={item} />
        </>
      ) : (
        answers
      )}
    </QuestionRowShell>
  );
}
