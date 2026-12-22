import type { AskPart, CardControl } from "@overlord/core/asks/parseForm";
import type { PendingAsk } from "@overlord/core/asks/reply";
import { type AskFormState, useAskForm } from "@overlord/core/asks/useAskForm";
import { usePanel } from "@overlord/core/panel/context";
import { headlinePartIndex } from "@overlord/core/questions/waiting";
import { type ReactNode, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { Alert, AlertDescription, AlertTitle } from "@/components/atoms/Alert";
import { Button } from "@/components/atoms/Button";
import { ErrorLine } from "@/components/atoms/ErrorLine";
import { isSendChord, SEND_SHORTCUT } from "@/lib/keys";
import { AskPartView } from "./AskPartView";

/** Busy controls keep focus (so it never falls to the page) and look disabled. */
const BUSY = "data-disabled:opacity-50 data-disabled:cursor-not-allowed";

/** The control to focus in the first of `form`'s parts matching `selector` that has one: a group's checked radio, else its first enabled input. */
function controlIn(form: HTMLFormElement | null, selector: string): HTMLElement | null {
  for (const part of form?.querySelectorAll(selector) ?? []) {
    const control =
      part.querySelector<HTMLElement>('input[type="radio"]:checked:not(:disabled)') ??
      part.querySelector<HTMLElement>(":is(input, select, textarea):not(:disabled)");
    if (control !== null) {
      return control;
    }
  }
  return null;
}

/**
 * Decline, set apart and drawn as danger, which asks before it ends the ask: "Decline to answer…" turns into the
 * question and Keep the ask / Decline in place. Busy buttons keep focus.
 */
export function DeclineAsk({
  session,
  busy,
  declining,
  onDecline,
  label = "Decline to answer…",
}: {
  readonly session: string;
  readonly busy: boolean;
  /** The closed button's words: the reader's action bar says "Decline…". */
  readonly label?: string;
  /** Whether the decline is in flight: its button then says so. */
  readonly declining: boolean;
  readonly onDecline: () => void;
}) {
  const [asking, setAsking] = useState(false);
  const keep = useRef<HTMLButtonElement>(null);
  const open = useRef<HTMLButtonElement>(null);
  if (!asking) {
    return (
      <Button
        className={`text-destructive ${BUSY}`}
        disabled={busy}
        focusableWhenDisabled
        onClick={() => {
          flushSync(() => setAsking(true));
          keep.current?.focus();
        }}
        ref={open}
        size="inline"
        type="button"
        variant="ghost"
      >
        {label}
      </Button>
    );
  }
  return (
    <span className="flex basis-full flex-wrap items-center gap-1.5">
      <span className="w-full text-xs text-pretty [overflow-wrap:anywhere]">
        Decline? {session} gets no answer and stops waiting.
      </span>
      <Button
        className={BUSY}
        disabled={busy}
        focusableWhenDisabled
        onClick={() => {
          flushSync(() => setAsking(false));
          open.current?.focus();
        }}
        ref={keep}
        size="inline"
        type="button"
        variant="outline"
      >
        Keep the ask
      </Button>
      <Button
        className={BUSY}
        disabled={busy}
        focusableWhenDisabled
        onClick={onDecline}
        size="inline"
        type="button"
        variant="destructive"
      >
        {declining ? "Declining…" : "Decline"}
      </Button>
    </span>
  );
}

/** How far the form is: what to fix once Send was refused, else what is answered. */
export function Progress({
  questions,
  done,
  problems,
}: {
  readonly questions: number;
  readonly done: number;
  readonly problems: number;
}) {
  if (problems > 0) {
    // Each problem is drawn under its control, and Send moves focus to the first; the alert says how many.
    return (
      <ErrorLine as="span" size="xs">
        {problems === 1 ? "One answer needs fixing." : `${problems} answers need fixing.`}
      </ErrorLine>
    );
  }
  return questions < 2 ? null : (
    <span className="text-xs text-muted-foreground tabular-nums">
      {done} of {questions} answered
    </span>
  );
}

/** The cards of a `<booldeck>` among a form's parts, in order. */
export function cardsOf(parts: readonly AskPart[]): readonly CardControl[] {
  return parts.filter((part): part is CardControl => part.kind === "card");
}

/**
 * A booldeck's progress in one line over a single-colour bar: "3 of 7 answered · 2 Yes · 1 No". The bar fills with the
 * answered share and is never green or red: only the chosen button of a card is tinted.
 */
export function TriageProgress({ cards }: { readonly cards: readonly CardControl[] }) {
  const yes = cards.filter((card) => card.value === true).length;
  const no = cards.filter((card) => card.value === false).length;
  const done = yes + no;
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <p className="text-xs text-muted-foreground tabular-nums" data-triage-progress="">
        {done} of {cards.length} answered · {yes} Yes · {no} No
        {done < cards.length ? ` · ${cards.length - done} skipped stay unanswered` : ""}
      </p>
      <div
        aria-label="Cards answered"
        aria-valuemax={cards.length}
        aria-valuemin={0}
        aria-valuenow={done}
        className="h-1 overflow-hidden rounded-full bg-muted"
        role="progressbar"
      >
        <div
          className="h-full bg-primary"
          style={{ width: `${cards.length === 0 ? 0 : (done / cards.length) * 100}%` }}
        />
      </div>
    </div>
  );
}

function onInlineSendChord(event: React.KeyboardEvent<HTMLFormElement>) {
  if (
    !event.defaultPrevented &&
    !event.repeat &&
    isSendChord(event) &&
    event.target instanceof Node &&
    event.currentTarget.contains(event.target)
  ) {
    event.preventDefault();
    event.currentTarget.requestSubmit();
  }
}

/**
 * The fields alone: prose, controls, progress and reply trouble. With an external action bar (`formId`) the reader
 * owns the send chord. `locked` keeps a settled reply read-only.
 */
export function AskFormFields({
  ask,
  state,
  formId,
  locked = false,
  headlineShown = false,
  children,
}: {
  readonly ask: PendingAsk;
  readonly state: AskFormState;
  readonly formId?: string;
  /** The reader shows the first paragraph as its title (`headlinePartIndex`): the form leaves it out. */
  readonly headlineShown?: boolean;
  readonly locked?: boolean;
  readonly children?: ReactNode;
}) {
  const form = useRef<HTMLFormElement>(null);
  const { lead, parts, problemOf, sending, setPart, submit, tried, trouble } = state;
  const disabled = locked || sending !== null;
  const cards = cardsOf(parts);
  const firstCard = parts.findIndex((part) => part.kind === "card");
  const headline = headlineShown ? headlinePartIndex(parts) : -1;
  return (
    <form
      aria-label={`${ask.session}'s ask`}
      className="flex min-w-0 flex-col gap-3"
      id={formId}
      noValidate
      onKeyDown={formId === undefined && !disabled ? onInlineSendChord : undefined}
      onSubmit={(event) => {
        event.preventDefault();
        if (disabled) {
          return;
        }
        const bad = submit();
        if (bad !== null) {
          controlIn(form.current, `[data-part="${bad}"]`)?.focus();
        }
      }}
      ref={form}
    >
      {parts.map((part, at) =>
        part.kind === "hidden" || at === headline ? null : (
          // biome-ignore lint/suspicious/noArrayIndexKey: the form fixes its parts, and two may share a name.
          <div className="min-w-0" data-part={at} key={at}>
            {at === firstCard ? <TriageProgress cards={cards} /> : null}
            <AskPartView
              disabled={disabled}
              session={ask.session}
              lead={at === lead}
              onChange={(next) => setPart(at, next)}
              part={part}
              problem={tried ? (problemOf[at] ?? null) : null}
            />
          </div>
        ),
      )}
      {trouble === null ? null : (
        <Alert
          className="[overflow-wrap:anywhere] *:w-full"
          variant={trouble.sent === "unknown" ? "warn" : "destructive"}
        >
          <AlertTitle>{trouble.title}</AlertTitle>
          <AlertDescription className="text-pretty">{trouble.text}</AlertDescription>
        </Alert>
      )}
      {children}
    </form>
  );
}

/**
 * A session's `ask` form with its own Send and Decline under it: read as the agent reads it, the session's own text
 * kept around its questions, every constraint checked before anything is sent, since the agent fails the whole ask on a
 * reply it refuses. A refusal leaves the answers in place and says the reply was not sent only when overlordd said so.
 * Decline ends the ask, and asks first. Once overlordd took the reply the form says so until the next snapshot takes
 * the ask away. The Questions tab's reader draws `AskFormFields` itself, with Send in its pinned action bar.
 */
export function AskForm({ ask }: { readonly ask: PendingAsk }) {
  const { act, project } = usePanel();
  const state = useAskForm({ act, ask, project });
  if (state.taken) {
    return <p className="text-xs text-muted-foreground">Sent to {ask.session}.</p>;
  }
  return (
    <AskFormFields ask={ask} state={state}>
      <div className="flex flex-wrap items-center gap-1.5">
        <Button
          aria-keyshortcuts={SEND_SHORTCUT.aria}
          className={`min-w-16 ${BUSY}`}
          disabled={state.sending !== null}
          focusableWhenDisabled
          size="inline"
          type="submit"
        >
          {state.sending === "answer" ? "Sending…" : "Send"}
        </Button>
        <Progress
          done={state.answeredCount}
          problems={state.tried ? state.problems : 0}
          questions={state.questionCount}
        />
        <span className="ml-auto">
          <DeclineAsk
            busy={state.sending !== null}
            declining={state.sending === "decline"}
            onDecline={state.decline}
            session={ask.session}
          />
        </span>
      </div>
    </AskFormFields>
  );
}
