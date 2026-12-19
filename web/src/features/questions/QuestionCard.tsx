import type { Question, QuestionState } from "@overlord/api/client/types.gen";
import type { AskReply } from "@overlord/core/asks/parseForm";
import { answerSaid, NOTE_MAX } from "@overlord/core/questions/question";
import { cn } from "cn";
import { useId, useState } from "react";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { Textarea } from "@/components/atoms/Textarea";
import { DeclineAsk } from "@/features/asks/AskForm";
import { InlineText } from "./InlineText";
import { type Data, QuestionBody, WRAP } from "./QuestionBodies";

/** What a state that is not open says under the title; an answered question says what was sent instead. */
const SETTLED: Readonly<Record<Exclude<QuestionState, "open" | "answered">, string>> = {
  dismissed: "Dismissed without an answer.",
  gone: "The session this was asked by is gone: nothing waits on an answer.",
  superseded: "Withdrawn: the asker took this question back or replaced it.",
};

function Note({
  value,
  disabled,
  onChange,
}: {
  readonly value: string;
  readonly disabled: boolean;
  readonly onChange: (next: string) => void;
}) {
  return (
    <Textarea
      aria-label="Note (optional)"
      className="min-h-16 max-w-[68ch] text-sm"
      disabled={disabled}
      maxLength={NOTE_MAX}
      onChange={(event) => onChange(event.target.value)}
      placeholder="Note (optional)"
      value={value}
    />
  );
}

/** The urgent reason in a danger box, then the facts the user needs, one line each, then the recommendation. */
function Facts({
  question,
  urgent,
}: {
  readonly question: Question;
  readonly urgent: string | null;
}) {
  return (
    <>
      {urgent === null ? null : (
        <div
          className="rounded-md border border-destructive-border bg-destructive-soft px-3 py-2 text-destructive"
          role="note"
        >
          <strong className="font-semibold">Urgent.</strong> {urgent}
        </div>
      )}
      {question.context.length === 0 ? null : (
        <ul className="flex max-w-[68ch] flex-col gap-1">
          {question.context.map((line, at) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: the lines are fixed by the question.
            <li className={WRAP} key={at}>
              <InlineText text={line} />
            </li>
          ))}
        </ul>
      )}
      {question.recommendation === null ? null : (
        <p className={cn("max-w-[68ch]", WRAP)}>
          <span className="font-medium">Recommended: </span>
          <InlineText text={question.recommendation} />
        </p>
      )}
    </>
  );
}

/** How a question that is not open ended: what was sent, or why nothing will be. */
function Outcome({
  question,
  state,
  answer,
}: {
  readonly question: Question;
  readonly state: QuestionState;
  readonly answer: Data | null;
}) {
  if (state === "open") {
    return null;
  }
  if (state !== "answered") {
    return (
      <p className="text-muted-foreground" role="status">
        {SETTLED[state]}
      </p>
    );
  }
  return (
    <div className="flex flex-col gap-0.5 text-muted-foreground" role="status">
      <span className="font-medium text-foreground">Your answer</span>
      {answerSaid(question, answer ?? {}).map((line) => (
        <span className={WRAP} key={line}>
          {line}
        </span>
      ))}
    </div>
  );
}

/**
 * A question a session put to the user (`question` tool), drawn natively from its fields: the title, the facts, the
 * recommendation, the template's controls, an optional note and a dismiss. Text only: every field is plain text with
 * inline Markdown (`InlineText`), never HTML. `onSend` takes the contract's `data` for the template (the note joined
 * when typed); the card is read-only once its `state` is not open, an answered one showing `answer`, what was sent.
 * `onDismiss` is the dock's own decline, absent where the host draws one. `locked` freezes an open card without saying
 * why (the host does), `hideTitle` leaves the title to the host's heading, `framed` false drops the box (the dock's
 * reader is the box), and `primary` marks the send button for the reader's ⌘↵.
 */
export function QuestionCard({
  question,
  state,
  answer,
  urgent,
  session,
  onSend,
  onDismiss,
  pending = false,
  failure = null,
  locked = false,
  hideTitle = false,
  framed = true,
  primary = false,
}: {
  readonly question: Question;
  readonly state: QuestionState;
  readonly answer: Data | null;
  readonly urgent: string | null;
  readonly session: string;
  readonly onSend: (data: AskReply) => void;
  readonly onDismiss?: () => void;
  readonly pending?: boolean;
  readonly failure?: string | null;
  readonly locked?: boolean;
  readonly hideTitle?: boolean;
  readonly framed?: boolean;
  readonly primary?: boolean;
}) {
  const titleId = useId();
  const [noted, setNoted] = useState("");
  const open = state === "open";
  const disabled = !open || locked || pending;
  const submit = (data: AskReply) => {
    const said = noted.trim();
    onSend(said === "" ? data : { ...data, note: said });
  };
  const note = open ? <Note disabled={disabled} onChange={setNoted} value={noted} /> : null;
  const trailing =
    open && onDismiss !== undefined ? (
      <DeclineAsk
        busy={locked || pending}
        declining={false}
        label="Dismiss…"
        onDecline={onDismiss}
        session={session}
      />
    ) : null;
  return (
    <section
      aria-labelledby={hideTitle ? undefined : titleId}
      className={cn(
        "flex min-w-0 flex-col gap-3 font-sans text-sm leading-relaxed",
        framed && "rounded-lg border bg-card p-3",
        framed && (urgent === null ? "border-border" : "border-destructive-border"),
      )}
      data-question={question.id}
      data-state={state}
    >
      {hideTitle ? null : (
        <h3 className={cn("font-semibold text-base text-pretty", WRAP)} id={titleId}>
          {question.title}
        </h3>
      )}
      <Facts question={question} urgent={urgent} />
      <Outcome answer={answer} question={question} state={state} />
      <QuestionBody
        answer={answer}
        disabled={disabled}
        note={note}
        primary={primary}
        q={question}
        submit={submit}
        trailing={trailing}
      />
      {failure === null ? null : (
        <ErrorLine className="text-pretty" size="xs">
          {failure}
        </ErrorLine>
      )}
    </section>
  );
}
