import {
  type UserApprovalCard,
  type UserApprovalTone,
  useUserApprovalCards,
} from "@overlord/core/approvals/approvals";
import { CircleAlertIcon, LoaderCircleIcon, ShieldCheckIcon } from "lucide-react";
import { memo } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CHAT_TEXT } from "./text";

const BADGE: Readonly<Record<UserApprovalTone, "info" | "ok" | "outline" | "warn">> = {
  info: "info",
  neutral: "outline",
  ok: "ok",
  warn: "warn",
};

/**
 * A verb acting for the user that a session or a token asked to run, in its chat: the exact call, who asked, why it
 * needs the user, and Approve or Deny while it waits; once answered, what came of it.
 */
export const UserApprovalCardView = memo(function UserApprovalCardView({
  card,
  deciding,
  failure,
  onApprove,
  onDeny,
}: {
  readonly card: UserApprovalCard;
  readonly deciding: boolean;
  readonly failure: string | null;
  readonly onApprove: () => void;
  readonly onDeny: () => void;
}) {
  return (
    <section
      aria-label={`Approval #${card.id}: ${card.title}`}
      className="flex min-w-0 max-w-(--measure) flex-col gap-3 rounded-lg border bg-card px-4 py-3 text-(length:--chat-label)"
    >
      <header className="flex items-start gap-2">
        <ShieldCheckIcon
          aria-hidden="true"
          className="mt-[0.3em] size-4 shrink-0 text-accent-foreground"
        />
        <h3
          className={`min-w-0 flex-1 font-medium text-pretty [overflow-wrap:anywhere] ${CHAT_TEXT}`}
        >
          {card.title}
        </h3>
        <Badge className="shrink-0" variant={BADGE[card.status.tone]}>
          {card.status.word}
        </Badge>
      </header>
      <p className={`text-pretty [overflow-wrap:anywhere] ${CHAT_TEXT}`}>
        <span className="text-muted-foreground">{card.requester} asks: </span>
        {card.why}
      </p>
      <section
        aria-label="Call"
        className="max-h-48 overflow-auto rounded-md border bg-muted px-3 py-2 focus-visible:outline-2 focus-visible:outline-ring"
        // biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling region is focusable so a keyboard can scroll it.
        tabIndex={0}
      >
        <pre className="font-mono text-xs leading-relaxed whitespace-pre-wrap text-foreground [overflow-wrap:anywhere]">
          {card.command}
        </pre>
      </section>
      <p className="text-(length:--chat-meta) text-muted-foreground">{card.note}</p>
      {card.outcome === null ? null : (
        <p className="text-muted-foreground" role="status">
          {card.outcome}
        </p>
      )}
      {failure === null ? null : (
        <p className="flex items-start gap-2 text-destructive" role="alert">
          <CircleAlertIcon aria-hidden="true" className="mt-[0.2em] size-4 shrink-0" />
          <span className="min-w-0 [overflow-wrap:anywhere]">
            Your answer didn't land: {failure}
          </span>
        </p>
      )}
      {card.open ? (
        <div className="flex flex-wrap items-center gap-2">
          <Button disabled={deciding} onClick={onApprove}>
            {deciding ? <LoaderCircleIcon aria-hidden="true" className="animate-spin" /> : null}
            Approve
          </Button>
          <Button disabled={deciding} onClick={onDeny} variant="outline">
            Deny
          </Button>
        </div>
      ) : null}
    </section>
  );
});

/** The approvals a chat shows over its composer: nothing while it has none. */
export function UserApprovals({
  session,
  main,
  project,
}: {
  readonly session: string;
  readonly main: boolean;
  readonly project: string;
}) {
  const { approve, cards, deciding, deny, failure } = useUserApprovalCards({
    main,
    project,
    session,
  });
  if (cards.length === 0) {
    return null;
  }
  return (
    <div className="flex min-w-0 flex-col gap-3">
      {cards.map((card) => (
        <UserApprovalCardView
          card={card}
          deciding={deciding === card.id}
          failure={failure?.id === card.id ? failure.message : null}
          key={card.id}
          onApprove={() => void approve(card)}
          onDeny={() => void deny(card)}
        />
      ))}
    </div>
  );
}
