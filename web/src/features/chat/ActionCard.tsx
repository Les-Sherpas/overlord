import type { ActionCard as Card } from "@overlord/core/chat/action-card";
import { LayoutDashboardIcon } from "lucide-react";
import { memo, type ReactNode } from "react";
import { ActionCardBody } from "./ActionCardBody";
import { CHAT_CARD, CHAT_TEXT } from "./text";

/**
 * A session's `card` call: its title and its body. In the chat it is display-only: a card with buttons asks the owner
 * something and is never drawn there, it waits in the head's Questions list (`asksTheOwner`), which draws this same card
 * with its answers as `children`, under the body. A card a newer one of the same id replaced (`revised`) says so.
 */
export const ActionCard = memo(function ActionCard({
  card,
  revised,
  children,
}: {
  readonly card: Card;
  readonly revised: boolean;
  readonly children?: ReactNode;
}) {
  return (
    <section aria-label={`Card: ${card.title}`} className={CHAT_CARD}>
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
        {revised ? (
          <span className="shrink-0 text-(length:--chat-meta) text-muted-foreground">Replaced</span>
        ) : null}
      </header>
      {card.body === undefined ? null : <ActionCardBody html={card.body} title={card.title} />}
      {children}
    </section>
  );
});
