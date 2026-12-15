import { snapshotQuery } from "@overlord/api/snapshot";
import { upgradeQuery } from "@overlord/api/upgrade/query";
import type { Vocab } from "@overlord/api/vocab";
import { type Card, cardLine } from "@overlord/core/chat/ticket-card";
import {
  type TicketStatus,
  type TicketView,
  ticketView,
  type UpgradeBadge,
  type UpgradeView,
  upgradeView,
} from "@overlord/core/chat/ticket-view";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import {
  ArrowUpRightIcon,
  CircleAlertIcon,
  CircleArrowUpIcon,
  CircleCheckIcon,
  CircleDashedIcon,
  CircleDotIcon,
  CircleHelpIcon,
  GitPullRequestArrowIcon,
  GitPullRequestIcon,
  LoaderCircleIcon,
  type LucideIcon,
} from "lucide-react";
import { memo, useState } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { UpgradeDialog } from "@/features/upgrade/UpgradeDialog";
import { TaskChip } from "./TaskChip";

type Tone = "purple" | "ok" | "warn" | "info" | "outline";

const TICKET_BADGE: Readonly<
  Record<TicketStatus, { readonly tone: Tone; readonly icon: LucideIcon; readonly word: string }>
> = {
  closed: { icon: CircleCheckIcon, tone: "ok", word: "Closed" },
  draft: { icon: CircleDashedIcon, tone: "outline", word: "No pull request yet" },
  pr: { icon: GitPullRequestArrowIcon, tone: "purple", word: "Pull request open" },
};

const UPGRADE_BADGE: Readonly<
  Record<UpgradeBadge, { readonly tone: Tone; readonly icon: LucideIcon; readonly word: string }>
> = {
  failed: { icon: CircleAlertIcon, tone: "warn", word: "Upgrade failed" },
  upgrade: { icon: CircleArrowUpIcon, tone: "info", word: "Waiting for an upgrade" },
  upgraded: { icon: CircleCheckIcon, tone: "ok", word: "Upgraded" },
  upgrading: { icon: LoaderCircleIcon, tone: "info", word: "Upgrading" },
};

function StateBadge({
  icon: Icon,
  tone,
  word,
}: {
  readonly icon: LucideIcon;
  readonly tone: Tone;
  readonly word: string;
}) {
  return (
    <Badge variant={tone}>
      <Icon aria-hidden="true" />
      {word}
    </Badge>
  );
}

/** The pull request, linked to GitHub when its address is known. */
function PrLink({ pr }: { readonly pr: { readonly number: number; readonly url: string | null } }) {
  const body = (
    <>
      <GitPullRequestIcon aria-hidden="true" className="size-3.5" />#{pr.number}
    </>
  );
  const look =
    "inline-flex shrink-0 items-center gap-1 rounded-md px-1.5 py-0.5 font-mono text-xs text-muted-foreground";
  if (pr.url === null) {
    return <span className={look}>{body}</span>;
  }
  return (
    <a
      className={cn(
        look,
        "hover:bg-muted hover:text-foreground focus-visible:outline-2 focus-visible:outline-ring",
      )}
      href={pr.url}
      rel="noreferrer"
      target="_blank"
      title={`Open pull request #${pr.number} on GitHub`}
    >
      {body}
      <ArrowUpRightIcon aria-hidden="true" className="size-3" />
    </a>
  );
}

const SHELL =
  "flex max-w-(--measure) flex-col gap-3 rounded-lg border bg-card px-4 py-3 text-(length:--chat-label)";

function Unknown({ slug, vocab }: { readonly slug: string; readonly vocab: Vocab }) {
  const ticket = word(vocab, "ticket");
  return (
    <section
      aria-label={`${word(vocab, "ticket", { sentence: true })} ${slug}`}
      className={cn(SHELL, "flex-row flex-wrap items-center gap-2")}
    >
      <StateBadge icon={CircleHelpIcon} tone="outline" word={`Unknown ${ticket}`} />
      <code className="font-mono text-xs text-muted-foreground">{slug}</code>
      <span className="text-xs text-muted-foreground">
        {`no ${ticket} by that slug in this ${word(vocab, "workspace")}`}
      </span>
    </section>
  );
}

/** One ticket on its way in: its badge, its pull request and the ticket itself. */
export function TicketCardView({
  view,
  vocab,
}: {
  readonly view: TicketView;
  /** The workspace's words: a card names a ticket as the workspace does. */
  readonly vocab: Vocab;
}) {
  if (view.kind === "unknown") {
    return <Unknown slug={view.slug} vocab={vocab} />;
  }
  return (
    <section
      aria-label={`${word(vocab, "ticket", { sentence: true })} ${view.task.id ?? view.task.slug}`}
      className={SHELL}
    >
      <header className="flex items-center gap-2">
        <StateBadge {...TICKET_BADGE[view.status]} />
        {view.pr === null ? null : (
          <span className="ml-auto">
            <PrLink pr={view.pr} />
          </span>
        )}
      </header>
      <p className="leading-relaxed">
        <TaskChip task={view.task} />
      </p>
    </section>
  );
}

/** The tickets an upgrade brings, each open or closed, and Upgrade… opening the footer's dialog. */
export function UpgradeCardView({
  view,
  vocab,
  upgrade,
}: {
  readonly view: UpgradeView;
  readonly vocab: Vocab;
  readonly upgrade: () => void;
}) {
  const button = (wide: boolean) => (
    <Button
      className={wide ? "w-full sm:hidden" : "ml-auto max-sm:hidden"}
      onClick={upgrade}
      size={wide ? "lg" : "sm"}
    >
      <CircleArrowUpIcon aria-hidden="true" />
      Upgrade…
    </Button>
  );
  return (
    <section aria-label="Upgrade" className={SHELL}>
      <header className="flex flex-wrap items-center gap-2">
        <StateBadge {...UPGRADE_BADGE[view.badge]} />
        <span className="text-xs text-muted-foreground">{view.line}</span>
        {view.action ? button(false) : null}
      </header>
      <ul className="flex flex-col divide-y divide-border-faint">
        {view.rows.map((row) => (
          <li
            className="flex items-start gap-3 py-2 first:pt-0 last:pb-0"
            key={row.kind === "ticket" ? row.task.slug : row.slug}
          >
            {row.kind === "unknown" ? (
              <>
                <CircleHelpIcon
                  aria-label={`Unknown ${word(vocab, "ticket")}`}
                  className="mt-1 size-3.5 shrink-0 text-muted-foreground"
                />
                <code className="font-mono text-xs leading-relaxed text-muted-foreground">
                  {row.slug}
                </code>
              </>
            ) : (
              <>
                {row.closed ? (
                  <CircleCheckIcon
                    aria-label="Closed"
                    className="mt-1 size-3.5 shrink-0 text-ok-core"
                  />
                ) : (
                  <CircleDotIcon aria-label="Open" className="mt-1 size-3.5 shrink-0 text-purple" />
                )}
                <span className="min-w-0 flex-1 leading-relaxed">
                  <TaskChip task={row.task} />
                </span>
                {row.pr === null ? null : <PrLink pr={row.pr} />}
              </>
            )}
          </li>
        ))}
      </ul>
      {view.action ? button(true) : null}
    </section>
  );
}

/**
 * The main session's `ticket_card`, drawn from overlord's facts as they are now: the snapshot the shell polls under the same
 * key, and the upgrade's status the footer reads.
 */
export const TicketCard = memo(function TicketCard({
  card,
  project,
}: {
  readonly card: Card;
  readonly project: string;
}) {
  const snapshot = useQuery(snapshotQuery(project));
  const upgrade = useQuery(upgradeQuery);
  const [upgrading, setUpgrading] = useState(false);
  if (snapshot.data === undefined) {
    // Not read yet, or not readable: the card's words, so it never vanishes from the conversation.
    return <p className="text-xs text-muted-foreground">Card · {cardLine(card)}</p>;
  }
  const panel = snapshot.data;
  const subjects = panel.table.subjects ?? [];
  const status = upgrade.data ?? null;
  if (card.kind === "upgrade") {
    return (
      <>
        <UpgradeCardView
          upgrade={() => setUpgrading(true)}
          view={upgradeView(card.slugs, subjects, status, panel.vocab)}
          vocab={panel.vocab}
        />
        {status === null ? null : (
          <UpgradeDialog onOpenChange={setUpgrading} open={upgrading} status={status} />
        )}
      </>
    );
  }
  return card.slugs.map((slug) => (
    <TicketCardView key={slug} view={ticketView(slug, subjects)} vocab={panel.vocab} />
  ));
});
