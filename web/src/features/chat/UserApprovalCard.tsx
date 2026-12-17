import { type UserApprovalCard, useUserApprovalCards } from "@overlord/core/approvals/approvals";
import { ShieldCheckIcon } from "lucide-react";
import { ApprovalShell } from "./ApprovalShell";
import { cardsText } from "./cards.i18n";

/**
 * A verb acting for the user that a session or a token asked to run, in its chat: the exact call, who asked, why it
 * needs the user, and Approve or Deny while it waits; once answered, what came of it.
 */
export function UserApprovalCardView({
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
    <ApprovalShell
      answer={{ approveLabel: cardsText("approve"), deciding, onApprove, onDeny, open: card.open }}
      asker={card.requester}
      command={{ label: cardsText("call"), text: card.command }}
      failure={failure === null ? null : cardsText("didntLand", { failure })}
      icon={ShieldCheckIcon}
      label={cardsText("approvalLabel", { id: card.id, title: card.title })}
      status={card.status}
      title={card.title}
      why={card.why}
    >
      <p className="text-(length:--chat-meta) text-muted-foreground">{card.note}</p>
      {card.outcome === null ? null : (
        <p className="text-muted-foreground" role="status">
          {card.outcome}
        </p>
      )}
    </ApprovalShell>
  );
}

/** The workspace's approvals, in the Brief: nothing while it has none. */
export function UserApprovals({
  project,
  sessions,
}: {
  readonly project: string;
  /** The workspace's sessions: whose requests are listed. */
  readonly sessions: readonly string[];
}) {
  const { approve, cards, deciding, deny, failure } = useUserApprovalCards({
    project,
    sessions,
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
