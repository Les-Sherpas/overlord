import { type UserApprovalCard, useUserApprovalCards } from "@overlord/core/approvals/approvals";
import { ShieldCheckIcon } from "lucide-react";
import { ApprovalShell } from "./ApprovalShell";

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
      approveLabel="Approve"
      asker={card.requester}
      command={card.command}
      commandLabel="Call"
      deciding={deciding}
      failure={failure === null ? null : <>Your answer didn't land: {failure}</>}
      icon={ShieldCheckIcon}
      label={`Approval #${card.id}: ${card.title}`}
      onApprove={onApprove}
      onDeny={onDeny}
      open={card.open}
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
