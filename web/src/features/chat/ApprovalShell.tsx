import { CircleAlertIcon, LoaderCircleIcon, type LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { cardsText } from "./cards.i18n";
import { CHAT_CARD, CHAT_TEXT } from "./text";

/** An approval's status tone, as both approval models (a verb for the user, a node's machine change) name it. */
type ApprovalTone = "info" | "neutral" | "ok" | "warn";

const BADGE: Readonly<Record<ApprovalTone, "info" | "ok" | "outline" | "warn">> = {
  info: "info",
  neutral: "outline",
  ok: "ok",
  warn: "warn",
};

/**
 * The frame every approval card in a chat shares: its title and status, who asks and why, the exact command in a
 * region the keyboard can scroll, then the card's own lines (`children`), why the last answer did not land, and
 * Approve or Deny while it is open.
 */
export function ApprovalShell({
  label,
  icon: Icon,
  title,
  status,
  asker,
  why,
  command,
  failure,
  answer,
  children,
}: {
  /** The card's accessible name. */
  readonly label: string;
  readonly icon: LucideIcon;
  readonly title: string;
  readonly status: { readonly tone: ApprovalTone; readonly word: string };
  readonly asker: string;
  readonly why: string;
  /** The exact command or call, in a region named `label`. */
  readonly command: { readonly label: string; readonly text: string };
  /** What to say about the last answer that did not land; null when none failed. */
  readonly failure: ReactNode;
  /** How the card is answered: Approve and Deny, shown while `open`. */
  readonly answer: {
    /** The approval still waits for an answer: the buttons show. */
    readonly open: boolean;
    /** This card's answer is under way. */
    readonly deciding: boolean;
    readonly approveLabel: string;
    readonly deniable?: boolean;
    readonly onApprove: () => void;
    readonly onDeny: () => void;
  };
  readonly children: ReactNode;
}) {
  return (
    <section aria-label={label} className={CHAT_CARD}>
      <header className="flex items-start gap-2">
        <Icon aria-hidden="true" className="mt-[0.3em] size-4 shrink-0 text-accent-foreground" />
        <h3
          className={`min-w-0 flex-1 font-medium text-pretty [overflow-wrap:anywhere] ${CHAT_TEXT}`}
        >
          {title}
        </h3>
        <Badge className="shrink-0" variant={BADGE[status.tone]}>
          {status.word}
        </Badge>
      </header>
      <p className={`text-pretty [overflow-wrap:anywhere] ${CHAT_TEXT}`}>
        <span className="text-muted-foreground">{cardsText("approvalAsks", { asker })}</span>
        {why}
      </p>
      {/* A region the keyboard reaches: a long command scrolls inside it. */}
      <section
        aria-label={command.label}
        className="max-h-48 overflow-auto rounded-md border bg-muted px-3 py-2 focus-visible:outline-2 focus-visible:outline-ring"
        // biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling region is focusable so a keyboard can scroll it.
        tabIndex={0}
      >
        <pre className="font-mono text-xs leading-relaxed whitespace-pre-wrap text-foreground [overflow-wrap:anywhere]">
          {command.text}
        </pre>
      </section>
      {children}
      {failure === null ? null : (
        <p className="flex items-start gap-2 text-destructive" role="alert">
          <CircleAlertIcon aria-hidden="true" className="mt-[0.2em] size-4 shrink-0" />
          <span className="min-w-0 [overflow-wrap:anywhere]">{failure}</span>
        </p>
      )}
      {answer.open ? (
        <div className="flex flex-wrap items-center gap-2">
          <Button disabled={answer.deciding} onClick={answer.onApprove}>
            {answer.deciding ? (
              <LoaderCircleIcon aria-hidden="true" className="animate-spin" />
            ) : null}
            {answer.approveLabel}
          </Button>
          {answer.deniable === false ? null : (
            <Button disabled={answer.deciding} onClick={answer.onDeny} variant="outline">
              {cardsText("deny")}
            </Button>
          )}
        </div>
      ) : null}
    </section>
  );
}
