import {
  DOING_HEADING,
  DONE_HEADING,
  type WeeklyChantier,
  weekLabel,
  weekly,
  weeklyMarkdown,
} from "@overlord/core/chantiers/weekly";
import type { DashboardCard } from "@overlord/core/dashboard/cards";
import { CheckIcon, ChevronLeftIcon, ChevronRightIcon, CopyIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
import { useCopy } from "@/lib/copy";
import { Card } from "./Card";

function Block({
  chantiers,
  empty,
  heading,
}: {
  readonly chantiers: readonly WeeklyChantier[];
  readonly empty: string;
  readonly heading: string;
}) {
  return (
    <div className="flex flex-col gap-1.5">
      <h3 className="font-semibold text-foreground text-xs">{heading}</h3>
      {chantiers.length === 0 ? (
        <p className="text-muted-foreground text-xs">{empty}</p>
      ) : (
        chantiers.map((c) => (
          <div className="flex flex-col gap-0.5" key={c.title}>
            <h4 className="text-2xs text-muted-foreground uppercase tracking-wide">{c.title}</h4>
            <ul className="flex list-disc flex-col gap-0.5 pl-4 text-foreground text-xs/relaxed [overflow-wrap:anywhere]">
              {c.steps.map((step, i) => (
                // A step may repeat its words under one chantier: its place tells them apart.
                // biome-ignore lint/suspicious/noArrayIndexKey: the list is redrawn whole, never reordered
                <li key={`${i}:${step}`}>{step}</li>
              ))}
            </ul>
          </div>
        ))
      )}
    </div>
  );
}

/**
 * The weekly (`chantiers.week-start`): the steps in progress, and the steps of the done file dated in the week shown,
 * both under their chantier. The arrows go a week back or forward, never past the week that holds today; Copy writes
 * the same as Markdown.
 */
export function WeeklyCard({
  card,
}: {
  readonly card: Extract<DashboardCard, { readonly kind: "weekly" }>;
}) {
  const [offset, setOffset] = useState(0);
  const { copied, copy } = useCopy("Couldn't copy the weekly");
  const report = weekly(card.chantiers, card.now, offset);
  const label = weekLabel(report.week);
  return (
    <Card
      actions={
        <>
          <Button
            aria-label="Previous week"
            onClick={() => setOffset(offset + 1)}
            className="border-transparent bg-transparent text-muted-foreground"
            size="inline"
            iconOnly
            title="Previous week"
            variant="ghost"
          >
            <ChevronLeftIcon />
          </Button>
          <span className="text-2xs text-muted-foreground tabular-nums">{label}</span>
          <Button
            aria-label="Next week"
            disabled={offset === 0}
            onClick={() => setOffset(offset - 1)}
            className="border-transparent bg-transparent text-muted-foreground"
            size="inline"
            iconOnly
            title="Next week"
            variant="ghost"
          >
            <ChevronRightIcon />
          </Button>
          <Button
            aria-label="Copy as Markdown"
            onClick={() => copy(weeklyMarkdown(report))}
            size="inline"
            iconOnly
            title="Copy as Markdown"
            variant="outline"
          >
            {copied ? <CheckIcon /> : <CopyIcon />}
          </Button>
        </>
      }
      card={card}
      title="Weekly"
    >
      <div className="flex flex-col gap-3">
        {report.current ? (
          <Block chantiers={report.doing} empty="Nothing in progress." heading={DOING_HEADING} />
        ) : null}
        <Block chantiers={report.done} empty="Nothing done this week." heading={DONE_HEADING} />
      </div>
    </Card>
  );
}
