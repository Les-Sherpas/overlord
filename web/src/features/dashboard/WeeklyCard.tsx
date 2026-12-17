import {
  type WeeklyChantier,
  weekLabel,
  weekly,
  weeklyMarkdown,
} from "@overlord/core/chantiers/weekly";
import { weeklyText } from "@overlord/core/chantiers/weekly.i18n";
import type { DashboardCard } from "@overlord/core/dashboard/cards";
import { CheckIcon, ChevronLeftIcon, ChevronRightIcon, CopyIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { useCopy } from "@/lib/copy";
import { Card } from "./Card";
import { dashboardText } from "./dashboard.i18n";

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
  const { copied, copy } = useCopy(dashboardText("copyFailed"));
  const report = weekly(card.chantiers, card.now, offset);
  const label = weekLabel(report.week);
  return (
    <Card
      actions={
        <>
          <Button
            aria-label={dashboardText("previousWeek")}
            onClick={() => setOffset(offset + 1)}
            className="border-transparent bg-transparent text-muted-foreground"
            size="icon-xs"
            title={dashboardText("previousWeek")}
            variant="ghost"
          >
            <ChevronLeftIcon />
          </Button>
          <span className="text-2xs text-muted-foreground tabular-nums">{label}</span>
          <Button
            aria-label={dashboardText("nextWeek")}
            disabled={offset === 0}
            onClick={() => setOffset(offset - 1)}
            className="border-transparent bg-transparent text-muted-foreground"
            size="icon-xs"
            title={dashboardText("nextWeek")}
            variant="ghost"
          >
            <ChevronRightIcon />
          </Button>
          <Button
            aria-label={dashboardText("copyMarkdown")}
            onClick={() => copy(weeklyMarkdown(report))}
            size="icon-xs"
            title={dashboardText("copyMarkdown")}
            variant="outline"
          >
            {copied ? <CheckIcon /> : <CopyIcon />}
          </Button>
        </>
      }
      card={card}
      title={dashboardText("weekly")}
    >
      <div className="flex flex-col gap-3">
        {report.current ? (
          <Block
            chantiers={report.doing}
            empty={weeklyText("nothingDoing")}
            heading={weeklyText("doingHeading")}
          />
        ) : null}
        <Block
          chantiers={report.done}
          empty={weeklyText("nothingDone")}
          heading={weeklyText("doneHeading")}
        />
      </div>
    </Card>
  );
}
