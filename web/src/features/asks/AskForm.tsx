import type { PendingAsk } from "@overlord/core/asks/reply";
import { useAskForm } from "@overlord/core/asks/useAskForm";
import { usePanel } from "@overlord/core/panel/context";
import { useRef, useState } from "react";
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
}: {
  readonly session: string;
  readonly busy: boolean;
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
        size="xs"
        type="button"
        variant="ghost"
      >
        Decline to answer…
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
        size="xs"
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
        size="xs"
        type="button"
        variant="destructive"
      >
        {declining ? "Declining…" : "Decline"}
      </Button>
    </span>
  );
}

/** How far the form is: what to fix once Send was refused, else what is answered. */
function Progress({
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

/**
 * A session's `ask` form, answered in place in its Questions row: read as the agent reads it, the session's own text
 * kept around its questions, every constraint checked before anything is sent, since the agent fails the whole ask on a
 * reply it refuses. A refusal leaves the answers in place and says the reply was not sent only when overlordd said so.
 * Closing the list keeps the ask waiting and its draft; Decline ends the ask, and asks first. Once overlordd took the
 * reply the row says so until the next snapshot takes it away.
 */
export function AskForm({ ask }: { readonly ask: PendingAsk }) {
  const { act, project } = usePanel();
  const form = useRef<HTMLFormElement>(null);
  const {
    answeredCount,
    decline,
    lead,
    parts,
    problemOf,
    problems,
    questionCount,
    sending,
    setPart,
    submit,
    taken,
    tried,
    trouble,
  } = useAskForm({ act, ask, project });
  if (taken) {
    return <p className="text-xs text-muted-foreground">Sent to {ask.session}.</p>;
  }
  return (
    <form
      aria-label={`${ask.session}'s ask`}
      className="flex min-w-0 flex-col gap-3"
      noValidate
      onKeyDown={(event) => {
        if (isSendChord(event)) {
          event.preventDefault();
          event.currentTarget.requestSubmit();
        }
      }}
      onSubmit={(event) => {
        event.preventDefault();
        const bad = submit();
        if (bad !== null) {
          controlIn(form.current, `[data-part="${bad}"]`)?.focus();
        }
      }}
      ref={form}
    >
      {parts.map((part, at) =>
        part.kind === "hidden" ? null : (
          // biome-ignore lint/suspicious/noArrayIndexKey: the form fixes its parts, and two may share a name.
          <div className="min-w-0" data-part={at} key={at}>
            <AskPartView
              disabled={false}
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
      <div className="flex flex-wrap items-center gap-1.5">
        <Button
          aria-keyshortcuts={SEND_SHORTCUT.aria}
          className={`min-w-16 ${BUSY}`}
          disabled={sending !== null}
          focusableWhenDisabled
          size="xs"
          type="submit"
        >
          {sending === "answer" ? "Sending…" : "Send"}
        </Button>
        <Progress done={answeredCount} problems={tried ? problems : 0} questions={questionCount} />
        <span className="ml-auto">
          <DeclineAsk
            busy={sending !== null}
            declining={sending === "decline"}
            onDecline={decline}
            session={ask.session}
          />
        </span>
      </div>
    </form>
  );
}
