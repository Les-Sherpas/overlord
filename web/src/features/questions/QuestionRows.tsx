import type { AskJson } from "@overlord/api/client/types.gen";
import type { DashboardItem } from "@overlord/core/dashboard/items";
import type { QuickChoice } from "@overlord/core/home/needs";
import { useQuickAnswer } from "@overlord/core/home/useQuickAnswer";
import { askIsStale, excerpt } from "@overlord/core/notes/lists";
import { agoPast } from "@overlord/core/time";
import { cn } from "cn";
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ErrorLine } from "@/components/ErrorLine";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { AskForm, DeclineAsk } from "@/features/asks/AskForm";
import { ActionCard } from "@/features/chat/ActionCard";
import { CiteItem } from "@/features/dashboard/CiteItem";
import { followInApp, type InAppLink } from "@/lib/links";

/** Past a day an age turns warn and semibold: the question has waited long. */
export function Age({
  at,
  now,
  stale,
  verb = "asked",
}: {
  readonly at: string | null;
  readonly now: number;
  readonly stale: boolean;
  /** What the screen reader hears before the age. */
  readonly verb?: string;
}) {
  const age = agoPast(at, now);
  return age === "" ? null : (
    <span
      className={cn("shrink-0 whitespace-nowrap tabular-nums", stale && "font-semibold text-warn")}
    >
      <span className="sr-only">{verb} </span>
      {age}
    </span>
  );
}

/** A row's left bar: red for urgent or broken, amber for a question past a day or a card in the warn tone. */
export type RowBar = "danger" | "warn";

const BAR: Readonly<Record<RowBar, string>> = {
  danger: "bg-destructive-core",
  warn: "bg-warn-core",
};

/**
 * The question in prose, cut at three lines; Show all, under a cut one, unfolds it. `relative` keeps the toggle over a
 * linked row's stretched band.
 */
function RowSummary({ text }: { readonly text: string }) {
  const para = useRef<HTMLParagraphElement>(null);
  const [full, setFull] = useState(false);
  const [cut, setCut] = useState(false);
  useLayoutEffect(() => {
    const p = para.current;
    if (p === null || full) {
      return;
    }
    const measure = () => setCut(p.scrollHeight > p.clientHeight);
    measure();
    const seen = new ResizeObserver(measure);
    seen.observe(p);
    return () => seen.disconnect();
  }, [full]);
  return (
    <div className="flex flex-col items-start">
      <p
        className={cn("text-pretty text-sm break-words", !full && "line-clamp-3")}
        ref={para}
        title={full ? undefined : text}
      >
        {text}
      </p>
      {cut ? (
        <Button
          aria-expanded={full}
          className="relative px-0"
          onClick={() => setFull(!full)}
          size="xs"
          variant="link"
        >
          {full ? "Show less" : "Show all"}
        </Button>
      ) : null}
    </div>
  );
}

/**
 * One row: who asks and since when, the question in prose, then the row's answers and Cite. With `link`, the asker is
 * a link whose `::before` spans the row, so a click anywhere on it follows the link; the row's controls are
 * `relative`, drawn over that band.
 */
export function QuestionRowShell({
  asker,
  link,
  age,
  summary,
  detail,
  body,
  failure,
  bar,
  chip,
  note,
  pointed = false,
  children,
}: {
  readonly asker: string;
  /** Where the whole row leads; `title` describes it. None: the row is not a link. */
  readonly link?: (InAppLink & { readonly title: string }) | undefined;
  readonly age: ReactNode;
  /** The question in prose; none when `body` is a card, which carries its own title. */
  readonly summary?: string | undefined;
  /** The colour of the bar down the row's left edge; none draws none. */
  readonly bar?: RowBar | undefined;
  /** A chip before the asker's name. */
  readonly chip?: ReactNode;
  /** A line under the summary, in prose. */
  readonly note?: ReactNode;
  /** The exact call an approval asks to run, in mono under the question. */
  readonly detail?: string;
  /** A card's own body, drawn between the question and its answers. */
  readonly body?: ReactNode;
  readonly failure?: string | null | undefined;
  /** The list was opened at this row: it scrolls into view. */
  readonly pointed?: boolean;
  readonly children?: ReactNode;
}) {
  const row = useRef<HTMLLIElement>(null);
  useEffect(() => {
    if (pointed) {
      row.current?.scrollIntoView?.({ block: "nearest" });
    }
  }, [pointed]);
  return (
    <li
      data-pointed={pointed ? "" : undefined}
      ref={row}
      className={cn(
        "relative flex shrink-0 flex-col gap-1.5 border-b border-border-faint px-3 py-2.5 last:border-b-0 pointer-coarse:py-3",
        link !== undefined &&
          "cursor-pointer hover:bg-muted/70 has-[[data-row-link]:focus-visible]:bg-muted/70",
      )}
      data-bar={bar}
    >
      {bar === undefined ? null : (
        <span aria-hidden="true" className={`absolute inset-y-0 left-0 w-1 ${BAR[bar]}`} />
      )}
      <div className="flex items-baseline justify-between gap-2 text-xs text-muted-foreground">
        <span className="flex min-w-0 items-center gap-1.5">
          {chip}
          {link === undefined ? (
            <span className="min-w-0 truncate font-medium text-foreground">{asker}</span>
          ) : (
            <a
              className="min-w-0 truncate font-medium text-foreground outline-none before:absolute before:inset-0 before:content-[''] focus-visible:underline"
              data-row-link=""
              href={link.href}
              onClick={(event) => followInApp(event, link.follow)}
              title={link.title}
            >
              {asker}
            </a>
          )}
        </span>
        {age}
      </div>
      {summary === undefined ? null : <RowSummary text={summary} />}
      {note === undefined ? null : (
        <div className="relative text-pretty text-xs text-muted-foreground">{note}</div>
      )}
      {detail === undefined ? null : (
        <code className="relative block max-h-24 overflow-y-auto rounded-sm bg-muted px-2 py-1 font-mono text-muted-foreground text-xs break-all whitespace-pre-wrap">
          {detail}
        </code>
      )}
      {body}
      {children === undefined ? null : (
        <div className="relative flex flex-wrap items-center gap-1.5">{children}</div>
      )}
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
 * An open ask, answered in its row and nowhere else. A card is drawn as the chat draws one (`ActionCard`: title and themed
 * body) with its buttons under it, a note and Decline. A plain choice of two or three short options is its one-tap
 * buttons; any other form is drawn in place (`AskForm`) with Send and Decline. Cite sits with the answers.
 */
export function AskRow({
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
      age={<Age at={ask.created} now={now} stale={stale} />}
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
