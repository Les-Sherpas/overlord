import type { PendingAsk } from "@overlord/core/asks/reply";
import { useAskReply } from "@overlord/core/asks/reply";
import type { ActionCard as Card, CardAction } from "@overlord/core/chat/action-card";
import type { Answer } from "@overlord/core/chat/answers";
import type { Act } from "@overlord/core/panel/actions";
import { cn } from "cn";
import { CheckIcon, CircleSlashIcon, LayoutDashboardIcon } from "lucide-react";
import { memo, useState } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import { ActionCardBody } from "./ActionCardBody";
import { cardsText } from "./cards.i18n";
import { CHAT_CARD, CHAT_TEXT } from "./text";

/** The longest note the user may add to their choice (`MAX_NOTE` of `session_files/action_card.rs`). */
const MAX_NOTE = 4_000;

function Frame({
  card,
  state,
  children,
}: {
  readonly card: Card;
  readonly state: string | null;
  readonly children?: React.ReactNode;
}) {
  return (
    <section aria-label={cardsText("cardLabel", { title: card.title })} className={CHAT_CARD}>
      <header className="flex items-start gap-2">
        <LayoutDashboardIcon
          aria-hidden="true"
          className="mt-[0.3em] size-4 shrink-0 text-accent-foreground"
        />
        <h3
          className={`min-w-0 flex-1 font-medium text-pretty [overflow-wrap:anywhere] ${CHAT_TEXT}`}
        >
          {card.title}
        </h3>
        {state === null ? null : (
          <span className="shrink-0 text-(length:--chat-meta) text-muted-foreground">{state}</span>
        )}
      </header>
      {card.body === undefined ? null : <ActionCardBody html={card.body} title={card.title} />}
      {children}
    </section>
  );
}

function variantOf(action: CardAction): "default" | "destructive" | "outline" {
  if (action.danger) {
    return "destructive";
  }
  return action.default ? "default" : "outline";
}

/** The card's buttons, answerable: a click sends its action and the optional note; Dismiss ends it unanswered. */
function Open({
  card,
  ask,
  act,
}: {
  readonly card: Card;
  readonly ask: PendingAsk;
  readonly act: (a: Act) => void;
}) {
  const [sent, setSent] = useState(false);
  const [note, setNote] = useState("");
  const { send, sending, trouble } = useAskReply(ask, act, () => setSent(true));
  const frozen = sent || sending !== null;
  let state: string | null = null;
  if (sent) {
    state = cardsText("sent");
  } else if (sending !== null) {
    state = cardsText("sending");
  }
  const trimmed = note.trim();
  return (
    <Frame card={card} state={state}>
      <Textarea
        aria-label={cardsText("noteLabel")}
        disabled={frozen}
        maxLength={MAX_NOTE}
        onChange={(event) => setNote(event.currentTarget.value)}
        placeholder={cardsText("notePlaceholder")}
        value={note}
      />
      {trouble === null ? null : (
        <Alert
          className="[overflow-wrap:anywhere] *:w-full"
          // i18n-ignore: variant names
          variant={trouble.sent === "unknown" ? "warn" : "destructive"}
        >
          <AlertTitle>{trouble.title}</AlertTitle>
          <AlertDescription className="text-pretty">{trouble.text}</AlertDescription>
        </Alert>
      )}
      <div className={cn("flex flex-wrap items-center gap-2")}>
        {card.actions.map((action) => (
          <Button
            className="max-sm:h-11"
            disabled={frozen}
            key={action.id}
            onClick={() =>
              send("answer", {
                data: { action: action.id, ...(trimmed === "" ? {} : { note: trimmed }) },
                lines: action.label,
              })
            }
            size="sm"
            type="button"
            variant={variantOf(action)}
          >
            {action.label}
          </Button>
        ))}
        <Button
          className="max-sm:h-11"
          disabled={frozen}
          onClick={() => send("decline", { cancelled: true })}
          size="sm"
          type="button"
          variant="ghost"
        >
          {cardsText("dismiss")}
        </Button>
        <span className="text-xs text-muted-foreground max-sm:hidden">
          {cardsText("choiceReaches", { session: ask.session })}
        </span>
      </div>
    </Frame>
  );
}

function Settled({ card, answer }: { readonly card: Card; readonly answer: Answer }) {
  return (
    <Frame card={card} state={cardsText(answer.kind === "answered" ? "answered" : "dismissed")}>
      {answer.kind === "dismissed" ? (
        <p className="flex items-center gap-2 text-muted-foreground">
          <CircleSlashIcon aria-hidden="true" className="size-4" />
          {cardsText("dismissedNoChoice")}
        </p>
      ) : (
        <ul className={`flex flex-col gap-1 ${CHAT_TEXT}`}>
          {answer.lines.map((line, at) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: the answer's lines are fixed.
            <li className="flex items-start gap-2 [overflow-wrap:anywhere]" key={at}>
              <CheckIcon aria-hidden="true" className="mt-[0.3em] size-4 shrink-0 text-ok" />
              <span className="min-w-0 whitespace-pre-wrap">{line}</span>
            </li>
          ))}
        </ul>
      )}
    </Frame>
  );
}

/**
 * One of the main session's `card` calls in her chat. A card without buttons is only shown. One with buttons is
 * answerable in place while overlordd keeps it (`pending`, the snapshot's row for its call); once clicked, the choice as
 * she got it; not kept yet it says it is opening; no longer kept and never clicked, it says a newer version (`revised`)
 * replaced it, or that it is no longer open (the user wrote after it, or her session moved on).
 */
export const ActionCard = memo(function ActionCard({
  card,
  pending,
  answer,
  followed,
  revised,
  act,
}: {
  readonly card: Card;
  readonly pending: PendingAsk | undefined;
  readonly answer: Answer | undefined;
  readonly followed: boolean;
  readonly revised: boolean;
  readonly act: (a: Act) => void;
}) {
  if (card.actions.length === 0) {
    return <Frame card={card} state={revised ? cardsText("replaced") : null} />;
  }
  if (answer !== undefined) {
    return <Settled answer={answer} card={card} />;
  }
  if (pending !== undefined) {
    return <Open act={act} ask={pending} card={card} />;
  }
  let note = cardsText("opening");
  if (revised) {
    note = cardsText("replacedNewer");
  } else if (followed) {
    note = cardsText("noLongerOpen");
  }
  return <Frame card={card} state={note} />;
});
