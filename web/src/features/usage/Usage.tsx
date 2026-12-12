import type { UsageStatus } from "@overlord/api/client/types.gen";
import { forecastOfStatus } from "@overlord/core/usage/forecast";
import { type UsageAccount, useUsage, windowText } from "@overlord/core/usage/useUsage";
import { cn } from "cn";
import { ChevronUpIcon, CloudOffIcon, GaugeIcon } from "lucide-react";
import { useMemo, useState } from "react";
import { Popover, PopoverContent, PopoverTitle, PopoverTrigger } from "@/components/ui/popover";
import { SHEET_ROW, STRIP_CELL } from "@/features/shell/strip";
import { UsageForecast } from "./UsageForecast";
import { gaugeTone, UsageLine } from "./UsageLine";

/**
 * One account on two lines at every width, so rows stay aligned: its name with what is wrong with it (stale, failing
 * to refresh) on the right, then what each window has left and its reset, the 7-day one in its gauge tone (red when
 * little is left).
 */
function AccountRow({
  account,
  now,
  hot,
  onHot,
}: {
  readonly account: UsageAccount;
  readonly now: number;
  readonly hot: boolean;
  readonly onHot: (on: boolean) => void;
}) {
  const five = windowText("5h", account.fiveHour, now);
  const seven = windowText("7d", account.sevenDay, now);
  return (
    <li
      className={cn("-mx-1.5 flex flex-col gap-0.5 rounded-sm px-1.5 py-1.5", hot && "bg-accent")}
      data-hot={hot ? "true" : undefined}
      onPointerEnter={() => onHot(true)}
      onPointerLeave={() => onHot(false)}
    >
      <span className="flex items-baseline gap-2">
        <span className="min-w-0 flex-1 truncate font-medium">
          {account.label ?? "unnamed account"}
        </span>
        {account.stale ? <span className="shrink-0 text-warn">stale</span> : null}
        {account.lastError === null ? null : (
          <span className="shrink-0 text-destructive">refresh failing</span>
        )}
      </span>
      <span className="flex flex-wrap gap-x-3 tabular-nums">
        {five === null ? null : <span className="text-muted-foreground">{five}</span>}
        {seven === null ? null : (
          <span style={gaugeTone(account.sevenDay?.usedPct ?? 0)}>{seven}</span>
        )}
      </span>
    </li>
  );
}

/**
 * What the cell opens: the whole status line (the cell cuts it to one line, a phone to its key parts), each account's
 * windows and resets, and where the figures come from.
 */
function Details({
  answer,
  now,
  stale,
}: {
  readonly answer: UsageStatus;
  readonly now: number;
  readonly stale: boolean;
}) {
  const accounts = answer.status?.usage?.accounts ?? [];
  const forecast = useMemo(() => forecastOfStatus(answer.status, now), [answer.status, now]);
  // The account the list hovers lights its refills in the chart; the refills under the chart's cursor light theirs here.
  const [rowHot, setRowHot] = useState<number | null>(null);
  const [chartHot, setChartHot] = useState<readonly number[]>([]);
  return (
    <>
      <PopoverTitle className="text-sm font-medium">Subscription usage</PopoverTitle>
      <div className="flex flex-col gap-1 text-[0.8125rem] leading-6">
        <UsageLine now={now} status={answer.status} whole />
        {stale ? (
          <p className="flex items-center gap-1 text-xs text-warn">
            <CloudOffIcon aria-hidden="true" className="size-3.5" />
            Not updating: overlordd isn't answering, so these are the last figures read.
          </p>
        ) : null}
      </div>
      <UsageForecast forecast={forecast} hot={rowHot} onHot={setChartHot} />
      <h3 className="border-t pt-2 text-xs font-medium text-muted-foreground">Accounts</h3>
      {accounts.length === 0 ? (
        <p className="text-xs text-muted-foreground">No account reported yet.</p>
      ) : (
        <ul className="divide-y text-xs">
          {accounts.map((account, i) => (
            <AccountRow
              account={account}
              hot={rowHot === i || chartHot.includes(i)}
              // biome-ignore lint/suspicious/noArrayIndexKey: an account is its place in the answer, and two may share a label.
              key={i}
              now={now}
              onHot={(on) => setRowHot(on ? i : null)}
            />
          ))}
        </ul>
      )}
      <p className="text-xs text-muted-foreground">
        Figures from Mimic, as its status line shows them, read every 15 s.
      </p>
    </>
  );
}

/**
 * The subscription usage: Mimic's status line, from Mimic itself, and nothing when Mimic does not answer (no step in
 * the app fixes that). A click opens the per-account details, and while overlordd is silent the last answer stays,
 * marked as not updating. A cell of the footer strip (`strip`), or a row at the foot of a phone's rail sheet (`sheet`).
 */
export function Usage({
  project,
  variant = "strip",
}: {
  readonly project: string;
  readonly variant?: "strip" | "sheet";
}) {
  const { answer, now, stale } = useUsage(project);
  if (answer === undefined) {
    return null;
  }
  return (
    <Popover>
      <PopoverTrigger
        className={cn(
          variant === "strip" ? STRIP_CELL : SHEET_ROW,
          variant === "strip" && "data-popup-open:bg-accent",
          stale && "grayscale",
        )}
      >
        {variant === "sheet" ? <GaugeIcon aria-hidden="true" /> : null}
        {/* Named by what it shows, after a main session a screen reader hears: speech input can say what it sees. The
            spaces between the spans make the name read as words; flex lays out none of them. */}
        <span className="sr-only">Subscription</span>{" "}
        <span className="shrink-0 font-medium text-foreground">Usage</span>{" "}
        <span className="min-w-0 flex-1 overflow-hidden">
          <UsageLine now={now} status={answer.status} />
        </span>
        {stale ? (
          <span className="flex shrink-0 items-center gap-1 text-warn">
            <CloudOffIcon aria-hidden="true" className="size-3.5" />
            Not updating
          </span>
        ) : null}
        <ChevronUpIcon aria-hidden="true" className="size-3.5 shrink-0" />
      </PopoverTrigger>
      {/* Inset from the window's edge: flush with it, the popup's collision padding flips it to the other side. */}
      <PopoverContent
        align={variant === "strip" ? "end" : "start"}
        alignOffset={12}
        className="w-[min(30rem,calc(100vw-1.5rem))]"
        side="top"
      >
        <Details answer={answer} now={now} stale={stale} />
      </PopoverContent>
    </Popover>
  );
}
