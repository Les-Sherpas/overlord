import type { AskJson } from "@overlord/api/client/types.gen";
import type { DashboardItem } from "@overlord/core/dashboard/items";
import type { QuickChoice } from "@overlord/core/home/needs";
import { useQuickAnswer } from "@overlord/core/home/useQuickAnswer";
import { askIsStale, excerpt } from "@overlord/core/notes/lists";
import { usePanel } from "@overlord/core/panel/context";
import { agoPast } from "@overlord/core/time";
import type { ReactNode } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import { Button } from "@/components/ui/button";
import { ActionCardBody } from "@/features/chat/ActionCardBody";
import { CiteItem } from "@/features/dashboard/CiteItem";

/** Past a day an age turns warn and semibold: the question has waited long. */
export function Age({
  at,
  now,
  stale,
}: {
  readonly at: string | null;
  readonly now: number;
  readonly stale: boolean;
}) {
  const age = agoPast(at, now);
  return age === "" ? null : (
    <span className={stale ? "font-semibold text-warn tabular-nums" : "tabular-nums"}>
      <span className="sr-only">asked </span>
      {age}
    </span>
  );
}

/** One row: who asks and since when, the question in prose, then the row's answers and Cite. */
export function QuestionRowShell({
  asker,
  age,
  summary,
  detail,
  body,
  failure,
  children,
}: {
  readonly asker: string;
  readonly age: ReactNode;
  readonly summary: string;
  /** The exact call an approval asks to run, in mono under the question. */
  readonly detail?: string;
  /** A card's own body, drawn between the question and its answers. */
  readonly body?: ReactNode;
  readonly failure?: string | null | undefined;
  readonly children: ReactNode;
}) {
  return (
    <li className="flex flex-col gap-1.5 border-b border-border-faint px-3 py-2.5 last:border-b-0 pointer-coarse:py-3">
      <div className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
        <span className="min-w-0 truncate font-medium text-foreground">{asker}</span>
        {age}
      </div>
      <p className="line-clamp-3 text-pretty text-sm break-words" title={summary}>
        {summary}
      </p>
      {detail === undefined ? null : (
        <code className="block max-h-24 overflow-y-auto rounded-sm bg-muted px-2 py-1 font-mono text-muted-foreground text-xs break-all whitespace-pre-wrap">
          {detail}
        </code>
      )}
      {body}
      <div className="flex flex-wrap items-center gap-1.5">{children}</div>
      {failure == null ? null : (
        <ErrorLine className="text-pretty" size="xs">
          {failure}
        </ErrorLine>
      )}
    </li>
  );
}

/** A card's recommended action is the primary button, one that cannot be undone the destructive one. */
function variantOf(choice: QuickChoice): "default" | "destructive" | "outline" {
  if (choice.emphasis === "danger") {
    return "destructive";
  }
  return choice.emphasis === "default" ? "default" : "outline";
}

/**
 * An open ask: its one-tap answers when it has them, else Answer, which opens the ask dialog; and Cite. A card with
 * buttons shows its body and answers in a tap with its buttons, as it would in a chat; Note… opens the dialog for a
 * choice with a note, or to dismiss it.
 */
export function AskRow({
  ask,
  asker,
  item,
  now,
  onAnswer,
}: {
  readonly ask: AskJson;
  readonly asker: string;
  readonly item: DashboardItem;
  readonly now: number;
  readonly onAnswer: () => void;
}) {
  const { choices, failure, send } = useQuickAnswer(ask);
  const { answer } = usePanel();
  const short = excerpt(item.title);
  const body = ask.card?.body;
  return (
    <QuestionRowShell
      age={<Age at={ask.created} now={now} stale={askIsStale(ask, now)} />}
      asker={asker}
      body={
        body === undefined ? undefined : (
          <ActionCardBody className="max-h-64" html={body} title={item.title} />
        )
      }
      failure={failure}
      summary={item.title}
    >
      {choices === null ? (
        <Button
          aria-label={`Answer: ${short}`}
          onClick={() => {
            onAnswer();
            answer(ask);
          }}
          size="xs"
          variant="outline"
        >
          Answer
        </Button>
      ) : (
        choices.map((choice) => (
          <Button
            aria-label={`${choice.label}: ${short}`}
            key={choice.label}
            onClick={() => send(choice)}
            size="xs"
            variant={variantOf(choice)}
          >
            {choice.label}
          </Button>
        ))
      )}
      {ask.card === undefined ? null : (
        // The card's note and its dismissal live in the ask dialog, which draws its buttons as a form.
        <Button
          aria-label={`Answer with a note: ${short}`}
          onClick={() => {
            onAnswer();
            answer(ask);
          }}
          size="xs"
          variant="ghost"
        >
          Note…
        </Button>
      )}
      <CiteItem item={item} />
    </QuestionRowShell>
  );
}

/** What an approval row needs: its words, its answer state and the two answers. */
export type ApprovalRowProps = {
  readonly asker: string;
  readonly item: DashboardItem;
  readonly requested: string | null;
  readonly now: number;
  readonly approveLabel: string;
  readonly deciding: boolean;
  readonly failure: string | null;
  readonly onApprove: () => void;
  readonly onDeny: () => void;
  readonly command: string;
  readonly deniable?: boolean;
};

/** A waiting approval: the exact call is the cited item's facts; Approve and Deny as in the card. */
export function ApprovalRow({
  asker,
  item,
  requested,
  now,
  approveLabel,
  deciding,
  failure,
  onApprove,
  onDeny,
  command,
  deniable = true,
}: ApprovalRowProps) {
  const short = excerpt(item.title);
  return (
    <QuestionRowShell
      age={
        <Age
          at={requested}
          now={now}
          stale={requested !== null && askIsStale({ created: requested }, now)}
        />
      }
      asker={asker}
      detail={command}
      failure={failure === null ? null : `Your answer didn't land: ${failure}`}
      summary={item.title}
    >
      <Button
        aria-label={`${approveLabel}: ${short}`}
        disabled={deciding}
        onClick={onApprove}
        size="xs"
        variant="outline"
      >
        {approveLabel}
      </Button>
      {deniable ? (
        <Button
          aria-label={`Deny: ${short}`}
          disabled={deciding}
          onClick={onDeny}
          size="xs"
          variant="outline"
        >
          Deny
        </Button>
      ) : null}
      <CiteItem item={item} />
    </QuestionRowShell>
  );
}
