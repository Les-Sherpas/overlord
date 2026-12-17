import { type AskPart, parseAsk } from "@overlord/core/asks/parseForm";
import type { PendingAsk } from "@overlord/core/asks/reply";
import { useAskForm } from "@overlord/core/asks/useAskForm";
import type { Answer } from "@overlord/core/chat/answers";
import type { Act } from "@overlord/core/panel/actions";
import { cn } from "cn";
import { CheckIcon, CircleHelpIcon, CircleSlashIcon } from "lucide-react";
import { memo, type ReactNode, useMemo, useRef, useState } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { AskPartView } from "@/features/asks/AskControl";
import { controlIn } from "@/features/asks/AskDialog";
import { isSendChord, SEND_SHORTCUT } from "@/lib/keys";
import { cardsText } from "./cards.i18n";
import { CHAT_CARD, CHAT_TEXT } from "./text";

/** The form's title when it opens with a heading, and the parts after it. */
function titled(parts: readonly AskPart[]): { title: string | null; rest: readonly AskPart[] } {
  const [first] = parts;
  return first?.kind === "prose" && first.heading && first.markdown === undefined
    ? { rest: parts.slice(1), title: first.text }
    : { rest: parts, title: null };
}

/** The card's frame: the question mark, the title, and what the ask holds. */
function Frame({
  title,
  state,
  children,
}: {
  readonly title: string;
  readonly state: string | null;
  readonly children: ReactNode;
}) {
  return (
    <section aria-label={cardsText("askLabel", { title })} className={CHAT_CARD}>
      <header className="flex items-start gap-2">
        <CircleHelpIcon
          aria-hidden="true"
          className="mt-[0.3em] size-4 shrink-0 text-accent-foreground"
        />
        {/* The question is read like a reply: the chat's face, size and line height. */}
        <h3
          className={`min-w-0 flex-1 font-medium text-pretty [overflow-wrap:anywhere] ${CHAT_TEXT}`}
        >
          {title}
        </h3>
        {state === null ? null : (
          <span className="shrink-0 text-(length:--chat-meta) text-muted-foreground">{state}</span>
        )}
      </header>
      {children}
    </section>
  );
}

/** A settled ask: the user's answers as the main session got them, or that they dismissed it. */
function Settled({ title, answer }: { readonly title: string; readonly answer: Answer }) {
  return (
    <Frame state={cardsText(answer.kind === "answered" ? "answered" : "dismissed")} title={title}>
      {answer.kind === "dismissed" ? (
        <p className="flex items-center gap-2 text-muted-foreground">
          <CircleSlashIcon aria-hidden="true" className="size-4" />
          {cardsText("dismissedNoAnswer")}
        </p>
      ) : (
        <ul className={`flex flex-col gap-1 ${CHAT_TEXT}`}>
          {answer.lines.map((line, at) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: the answer's lines are fixed.
            <li className="flex items-start gap-2 [overflow-wrap:anywhere]" key={at}>
              <CheckIcon aria-hidden="true" className="mt-[0.3em] size-4 shrink-0 text-ok" />
              <span className="min-w-0">{line}</span>
            </li>
          ))}
        </ul>
      )}
    </Frame>
  );
}

/** The form read-only: an ask not open for answers yet (overlordd keeps it in a moment) or any more. */
function Frozen({
  session,
  html,
  note,
}: {
  readonly session: string;
  readonly html: string;
  readonly note: string;
}) {
  const { title, rest } = useMemo(() => titled(parseAsk(html, { other: true })), [html]);
  return (
    <Frame state={note} title={title ?? cardsText("asks", { session })}>
      {rest.map((part, at) =>
        part.kind === "hidden" ? null : (
          // biome-ignore lint/suspicious/noArrayIndexKey: the form fixes its parts.
          <div className="min-w-0" key={at}>
            <AskPartView
              session={session}
              disabled
              onChange={() => undefined}
              part={part}
              problem={null}
            />
          </div>
        ),
      )}
    </Frame>
  );
}

/** The form, answerable: Send (⌘↵) once every constraint passes, Dismiss to end it unanswered. */
function Open({
  ask,
  project,
  act,
}: {
  readonly ask: PendingAsk;
  readonly project: string;
  readonly act: (a: Act) => void;
}) {
  const [sent, setSent] = useState(false);
  // The form stays where it is once overlordd took the answer (`Sent`), rather than closing as the dialog does.
  const form = useAskForm({
    act,
    ask,
    onClose: () => undefined,
    onDone: () => setSent(true),
    project,
    settled: false,
  });
  const node = useRef<HTMLFormElement>(null);
  const { title, rest } = titled(form.parts);
  const offset = form.parts.length - rest.length;
  const frozen = sent || form.sending !== null;
  let state: string | null = null;
  if (sent) {
    state = cardsText("sent");
  } else if (form.sending !== null) {
    state = cardsText("sending");
  }
  return (
    <Frame state={state} title={title ?? cardsText("asks", { session: ask.session })}>
      <form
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
          const bad = form.submit();
          if (bad !== null) {
            controlIn(node.current, `[data-part="${bad}"]`)?.focus();
          }
        }}
        ref={node}
      >
        {rest.map((part, i) => {
          const at = i + offset;
          return part.kind === "hidden" ? null : (
            <div className="min-w-0" data-part={at} key={at}>
              <AskPartView
                session={ask.session}
                disabled={frozen}
                onChange={(next) => form.setPart(at, next)}
                part={part}
                problem={form.tried ? (form.problemOf[at] ?? null) : null}
              />
            </div>
          );
        })}
        {form.trouble === null ? null : (
          <Alert
            className="[overflow-wrap:anywhere] *:w-full"
            // i18n-ignore: variant names
            variant={form.trouble.sent === "unknown" ? "warn" : "destructive"}
          >
            <AlertTitle>{form.trouble.title}</AlertTitle>
            <AlertDescription className="text-pretty">{form.trouble.text}</AlertDescription>
          </Alert>
        )}
        <div
          className={cn(
            "flex flex-wrap items-center gap-2",
            // On a phone the buttons stay in reach while a long form scrolls.
            "max-sm:sticky max-sm:bottom-0 max-sm:-mx-4 max-sm:border-t max-sm:bg-card max-sm:px-4 max-sm:py-2",
          )}
        >
          <Button className="max-sm:h-11 max-sm:flex-1" disabled={frozen} size="sm" type="submit">
            {cardsText(form.sending === "answer" ? "sending" : "send")}
            {/* No opacity: at 70 % "Ctrl↵" fell to 4.1:1 (light) and 3.4:1 (dark) on the primary button. */}
            <kbd className="ml-1 font-sans text-xs font-normal max-sm:hidden">
              {SEND_SHORTCUT.shown}
            </kbd>
          </Button>
          <Button
            className="max-sm:h-11"
            disabled={frozen}
            onClick={form.decline}
            size="sm"
            type="button"
            variant="ghost"
          >
            {cardsText("dismiss")}
          </Button>
          <span className="text-xs text-muted-foreground max-sm:hidden">
            {cardsText("answerReaches", { session: ask.session })}
          </span>
        </div>
      </form>
    </Frame>
  );
}

/**
 * One of the main session's asks in her chat: the form she wrote, answerable in place while overlordd keeps it (`pending`, the
 * snapshot's row for its call); once answered, the answers as she got them. Not kept yet, it shows read-only as
 * opening; no longer kept and never answered, as superseded when a later ask replaced it, else as closed (her session
 * moved on).
 */
export const AskCard = memo(function AskCard({
  session,
  html,
  pending,
  answer,
  followed,
  superseded,
  project,
  act,
}: {
  readonly session: string;
  readonly html: string;
  readonly pending: PendingAsk | undefined;
  readonly answer: Answer | undefined;
  /** The user wrote to her after it: an ask with no row is closed, not opening. */
  readonly followed: boolean;
  /** A later ask of hers follows it: overlordd closed it for that one, so with no row it is superseded. */
  readonly superseded: boolean;
  readonly project: string;
  readonly act: (a: Act) => void;
}) {
  if (answer !== undefined) {
    const { title } = titled(parseAsk(html));
    return <Settled answer={answer} title={title ?? cardsText("asked", { session })} />;
  }
  if (pending !== undefined) {
    return <Open act={act} ask={pending} project={project} />;
  }
  let note = cardsText("opening");
  if (superseded) {
    note = cardsText("superseded");
  } else if (followed) {
    note = cardsText("noLongerOpen");
  }
  return <Frozen session={session} html={html} note={note} />;
});
