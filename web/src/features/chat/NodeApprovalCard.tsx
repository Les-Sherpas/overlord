import {
  type ApprovalCardView,
  type ApprovalTone,
  type Digest,
  useNodeApprovalCards,
} from "@overlord/core/node/approval";
import {
  CircleAlertIcon,
  CircleCheckIcon,
  CircleSlashIcon,
  LoaderCircleIcon,
  LockIcon,
  type LucideIcon,
  SquareTerminalIcon,
} from "lucide-react";
import { memo } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CHAT_TEXT } from "./text";

const BADGE: Readonly<Record<ApprovalTone, "info" | "ok" | "outline" | "warn">> = {
  info: "info",
  neutral: "outline",
  ok: "ok",
  warn: "warn",
};

const OUTCOME_ICON: Readonly<Record<ApprovalCardView["state"], LucideIcon>> = {
  approved: CircleCheckIcon,
  approving: LoaderCircleIcon,
  cancelled: CircleSlashIcon,
  denied: CircleSlashIcon,
  pending: CircleAlertIcon,
  refused: CircleAlertIcon,
};

/** A digest as the card shows it: its first digits, the whole one on hover and to a screen reader. */
function DigestLine({ label, digest }: { readonly label: string; readonly digest: Digest }) {
  return (
    <div className="flex min-w-0 items-baseline gap-2">
      <dt className="shrink-0">{label}</dt>
      <dd className="min-w-0 truncate font-mono text-foreground" title={digest.full}>
        <span aria-hidden="true">{digest.short}…</span>
        <span className="sr-only">{digest.full}</span>
      </dd>
    </div>
  );
}

/**
 * One machine change a session on a node asks for, in its chat: the exact command, why, the command's digest an
 * approval binds, and Approve or Deny while it waits; once decided, what came of it. No field asks for anything: a
 * password is never typed here.
 */
export const NodeApprovalCardView = memo(function NodeApprovalCardView({
  card,
  deciding,
  failure,
  onApprove,
  onDeny,
}: {
  readonly card: ApprovalCardView;
  /** This card's answer is under way. */
  readonly deciding: boolean;
  /** Why this card's last answer did not land. */
  readonly failure: string | null;
  readonly onApprove: () => void;
  readonly onDeny: () => void;
}) {
  const Outcome = OUTCOME_ICON[card.state];
  return (
    <section
      aria-label={`Approval: ${card.title}`}
      className="flex min-w-0 max-w-(--measure) flex-col gap-3 rounded-lg border bg-card px-4 py-3 text-(length:--chat-label)"
    >
      <header className="flex items-start gap-2">
        <SquareTerminalIcon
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
        <span className="text-muted-foreground">{card.session} asks: </span>
        {card.why}
      </p>
      {/* A region the keyboard reaches: a long command scrolls inside it. */}
      <section
        aria-label="Command"
        className="max-h-48 overflow-auto rounded-md border bg-muted px-3 py-2 focus-visible:outline-2 focus-visible:outline-ring"
        // biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling region is focusable so a keyboard can scroll it.
        tabIndex={0}
      >
        <pre className="font-mono text-xs leading-relaxed whitespace-pre-wrap text-foreground [overflow-wrap:anywhere]">
          {card.command}
        </pre>
      </section>
      <dl className="flex flex-col gap-1 text-(length:--chat-meta) text-muted-foreground">
        <DigestLine digest={card.commandDigest} label="Command SHA-256" />
        {card.scriptDigest === null ? null : (
          <DigestLine digest={card.scriptDigest} label="Script SHA-256 (stated, not checked)" />
        )}
      </dl>
      <p className="flex items-start gap-2 text-(length:--chat-meta) text-muted-foreground">
        <LockIcon aria-hidden="true" className="mt-[0.15em] size-3.5 shrink-0" />
        <span className="min-w-0">{card.note}</span>
      </p>
      {card.outcome === null ? null : (
        <p className="flex items-start gap-2 text-muted-foreground" role="status">
          <Outcome
            aria-hidden="true"
            className={
              card.state === "approved"
                ? "mt-[0.2em] size-4 shrink-0 text-ok"
                : "mt-[0.2em] size-4 shrink-0"
            }
          />
          <span className="min-w-0">{card.outcome}</span>
        </p>
      )}
      {failure === null ? null : (
        <p className="flex items-start gap-2 text-destructive" role="alert">
          <CircleAlertIcon aria-hidden="true" className="mt-[0.2em] size-4 shrink-0" />
          <span className="min-w-0 [overflow-wrap:anywhere]">
            Your answer didn't reach {card.nodeName}: {failure}
          </span>
        </p>
      )}
      {card.open ? (
        <div className="flex flex-wrap items-center gap-2">
          <Button disabled={deciding} onClick={onApprove}>
            {deciding ? <LoaderCircleIcon aria-hidden="true" className="animate-spin" /> : null}
            Approve and run
          </Button>
          {card.deniable ? (
            <Button disabled={deciding} onClick={onDeny} variant="outline">
              Deny
            </Button>
          ) : null}
        </div>
      ) : null}
    </section>
  );
});

/** Session `session`'s machine-change requests, over its composer: nothing while it has none. */
export function NodeApprovals({ session }: { readonly session: string }) {
  const { approve, cards, deciding, deny, failure } = useNodeApprovalCards(session);
  if (cards.length === 0) {
    return null;
  }
  return (
    <div className="flex min-w-0 flex-col gap-3">
      {cards.map((card) => (
        <NodeApprovalCardView
          card={card}
          deciding={deciding === card.key}
          failure={failure?.key === card.key ? failure.message : null}
          key={card.key}
          onApprove={() => void approve(card)}
          onDeny={() => void deny(card)}
        />
      ))}
    </div>
  );
}
