import { snapshotQuery } from "@overlord/api/snapshot";
import { NO_VOCAB, type Vocab } from "@overlord/api/vocab";
import type { DashboardCard } from "@overlord/core/dashboard/cards";
import type { Day, MergeMix, TaskMix } from "@overlord/core/dashboard/metrics";
import { openCount } from "@overlord/core/dashboard/metrics";
import { useDashboardCards } from "@overlord/core/dashboard/useCardItems";
import type { ScreenEntry } from "@overlord/core/plugins/registry";
import { word } from "@overlord/core/vocab";
import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { cn } from "cn";
import { PanelRightOpenIcon } from "lucide-react";
import type { ReactNode } from "react";
import { ROW_FOCUS } from "@/components/panel/Section";
import { Button } from "@/components/ui/button";
import { useDock } from "@/features/dock/DockProvider";
import { PluginFrame } from "@/features/plugins/PluginFrame";
import { SCREEN_ICONS } from "@/features/plugins/screenIcons";
import { CiteItem } from "./CiteItem";

/** One part of a bar or legend: its count, its words and the `-core` tone its square takes. */
type Part = { readonly count: number; readonly label: string; readonly tone: string };

/** A plugin card's frame height by its declared size (`CardDecl.size`), at least 96 or 176px, growing with the text size. */
const CARD_HEIGHT = { m: "11rem", s: "6rem" } as const;

/** A card's `%` handle: what typing `%` in the composer finds it by. */
function Handle({ value }: { readonly value: string }) {
  return (
    <span className="hidden max-w-24 shrink truncate rounded-sm border border-border px-1 font-mono text-muted-foreground text-xs @[20rem]:inline">
      %{value}
    </span>
  );
}

/** A card: its head (title, `%` handle, Cite and the head's own actions), then its body. */
function Card({
  card,
  title,
  actions,
  children,
}: {
  readonly card: DashboardCard;
  readonly title: ReactNode;
  readonly actions?: ReactNode;
  readonly children: ReactNode;
}) {
  return (
    <section
      aria-label={card.item.title}
      className="@container flex min-w-0 flex-col gap-3 rounded-xl border border-border bg-card p-3"
    >
      <div className="flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1">
        <h2 className="min-w-24 flex-1 truncate font-semibold text-foreground text-sm">{title}</h2>
        <Handle value={card.item.ref} />
        {actions}
        <CiteItem item={card.item} />
      </div>
      {children}
    </section>
  );
}

/** A bar split into its parts' widths, each in its tone; drawn for the eye, the legend says the numbers. */
function SplitBar({ parts }: { readonly parts: readonly Part[] }) {
  const total = parts.reduce((n, p) => n + p.count, 0);
  return (
    <div aria-hidden="true" className="flex h-2 w-full gap-px overflow-hidden rounded-sm bg-muted">
      {parts
        .filter((p) => p.count > 0)
        .map((p) => (
          <span className={p.tone} key={p.label} style={{ flexGrow: p.count, flexBasis: 0 }} />
        ))}
      {total === 0 ? <span className="flex-1" /> : null}
    </div>
  );
}

function Legend({ parts }: { readonly parts: readonly Part[] }) {
  return (
    <ul className="flex flex-wrap gap-x-4 gap-y-1 text-muted-foreground text-xs">
      {parts
        .filter((p) => p.count > 0)
        .map((p) => (
          <li className="flex items-center gap-1.5" key={p.label}>
            <span aria-hidden="true" className={cn("size-2 rounded-[1px]", p.tone)} />
            <span className="font-medium text-foreground tabular-nums">{p.count}</span>
            {p.label}
          </li>
        ))}
    </ul>
  );
}

function TasksCard({
  card,
  mix,
  project,
  vocab,
}: {
  readonly card: DashboardCard;
  readonly mix: TaskMix;
  readonly project: string;
  readonly vocab: Vocab;
}) {
  const parts: Part[] = [
    { count: mix.down, label: "down", tone: "bg-destructive-core" },
    { count: mix.stuck, label: "stuck", tone: "bg-warn-core" },
    { count: mix.asking, label: "asking you", tone: "bg-info-core" },
    { count: mix.working, label: "working", tone: "bg-ok-core" },
    { count: mix.waiting, label: "waiting", tone: "bg-subtle-foreground" },
  ];
  const open = openCount(mix);
  return (
    <Card
      card={card}
      title={
        <Link
          className={cn(
            ROW_FOCUS,
            "inline-flex items-center hover:underline pointer-coarse:min-h-11",
          )}
          search={{ project }}
          to="/tasks"
        >
          {word(vocab, "ticket", { many: true, sentence: true })}
        </Link>
      }
    >
      <p className="text-muted-foreground text-xs">
        <span className="font-semibold text-foreground text-sm tabular-nums">{open}</span> open
      </p>
      <SplitBar parts={parts} />
      <Legend parts={parts} />
      {mix.trouble.length === 0 ? null : (
        <ul className="flex flex-col gap-1 border-border-faint border-t pt-2 text-xs">
          {mix.trouble.map((t) => (
            <li className="flex min-w-0 items-center gap-2" key={t.slug}>
              <span className={cn("shrink-0", t.down ? "text-destructive" : "text-warn")}>
                [{t.down ? "down" : "stuck"}]
              </span>
              <Link
                className={cn(
                  ROW_FOCUS,
                  "min-w-0 truncate text-foreground hover:underline pointer-coarse:flex pointer-coarse:min-h-11 pointer-coarse:items-center",
                )}
                search={{ project, task: t.slug }}
                to="/tasks"
              >
                {t.title}
              </Link>
            </li>
          ))}
        </ul>
      )}
    </Card>
  );
}

const DAY_INITIAL = new Intl.DateTimeFormat("en", { weekday: "narrow" });
const DAY_NAME = new Intl.DateTimeFormat("en", { weekday: "long" });

function WeekCard({ card, days }: { readonly card: DashboardCard; readonly days: readonly Day[] }) {
  const most = Math.max(4, ...days.map((d) => d.closed));
  const closed = days.reduce((n, d) => n + d.closed, 0);
  const opened = days.reduce((n, d) => n + d.opened, 0);
  return (
    <Card card={card} title="This week">
      <p className="text-muted-foreground text-xs">
        <span className="font-semibold text-foreground text-sm tabular-nums">{closed}</span> done ·{" "}
        <span className="text-foreground tabular-nums">{opened}</span> opened
      </p>
      <ol className="grid h-20 grid-cols-7 items-end gap-1.5">
        {days.map((d, i) => (
          <li className="flex h-full flex-col items-center justify-end gap-1" key={d.start}>
            <span className="sr-only">
              {DAY_NAME.format(d.start)}: {d.closed} done, {d.opened} opened
            </span>
            <span aria-hidden="true" className="text-2xs text-foreground tabular-nums">
              {d.closed === 0 ? "" : d.closed}
            </span>
            <span
              aria-hidden="true"
              className={cn(
                "w-full rounded-[1px]",
                d.closed === 0 ? "h-px bg-border" : "bg-ok-core",
                i === days.length - 1 && d.closed > 0 && "bg-primary",
              )}
              style={d.closed === 0 ? undefined : { height: `${(d.closed / most) * 100}%` }}
            />
            <span
              aria-hidden="true"
              className={cn(
                "text-2xs tabular-nums",
                i === days.length - 1 ? "font-semibold text-foreground" : "text-muted-foreground",
              )}
            >
              {DAY_INITIAL.format(d.start)}
            </span>
          </li>
        ))}
      </ol>
    </Card>
  );
}

function MergeCard({ card, mix }: { readonly card: DashboardCard; readonly mix: MergeMix }) {
  const parts: Part[] = [
    { count: mix.merging, label: "merging", tone: "bg-primary" },
    { count: mix.ready, label: "ready", tone: "bg-ok-core" },
    { count: mix.preparing, label: "preparing", tone: "bg-subtle-foreground" },
  ];
  const queued = mix.merging + mix.ready + mix.preparing;
  const reviews = mix.reviews ?? 0;
  const reviewWords = reviews === 1 ? "review waits" : "reviews wait";
  return (
    <Card card={card} title="Merge queue">
      {queued + mix.merged === 0 ? (
        <p className="text-muted-foreground text-xs">
          <span className="font-semibold text-foreground text-sm tabular-nums">{reviews}</span>{" "}
          {reviewWords} for a reviewer
        </p>
      ) : (
        <>
          <p className="text-muted-foreground text-xs">
            <span className="font-semibold text-foreground text-sm tabular-nums">{queued}</span> in
            the queue
            {mix.merged === 0 ? null : (
              <>
                {" · "}
                <span className="text-foreground tabular-nums">{mix.merged}</span> merged
              </>
            )}
          </p>
          <SplitBar parts={parts} />
          <Legend parts={parts} />
          {reviews === 0 ? null : (
            <p className="text-muted-foreground text-xs">
              <span className="text-foreground tabular-nums">{reviews}</span> {reviewWords} for a
              reviewer
            </p>
          )}
        </>
      )}
    </Card>
  );
}

function PluginCard({
  card,
  screen,
}: {
  readonly card: DashboardCard;
  readonly screen: ScreenEntry;
}) {
  const dock = useDock();
  const badge = dock.state.screenStatus[screen.key]?.badge ?? null;
  const Icon = SCREEN_ICONS[screen.icon];
  return (
    <Card
      actions={
        <Button
          aria-label={`Open ${screen.title} as a tab`}
          className="border-transparent bg-transparent text-muted-foreground"
          onClick={() => dock.screens.open(screen.key)}
          size="icon-xs"
          title="Open as a tab"
          variant="ghost"
        >
          <PanelRightOpenIcon aria-hidden="true" />
        </Button>
      }
      card={card}
      title={
        <span className="flex min-w-0 items-center gap-2">
          <Icon aria-hidden="true" className="size-4 shrink-0 text-subtle-foreground" />
          <span className="truncate">{screen.title}</span>
          {badge === null ? null : (
            <span className="shrink-0 font-normal text-muted-foreground text-xs tabular-nums">
              {badge.count === null ? badge.label : `${badge.count} ${badge.label}`}
            </span>
          )}
        </span>
      }
    >
      <div
        className="-mx-3 -mb-3 flex flex-col border-border-faint border-t"
        style={{ minHeight: CARD_HEIGHT[screen.card?.size ?? "s"] }}
      >
        <PluginFrame screen={screen} surface="card" />
      </div>
    </Card>
  );
}

function CardOf({
  card,
  project,
  vocab,
}: {
  readonly card: DashboardCard;
  readonly project: string;
  readonly vocab: Vocab;
}) {
  switch (card.kind) {
    case "tasks":
      return <TasksCard card={card} mix={card.mix} project={project} vocab={vocab} />;
    case "week":
      return <WeekCard card={card} days={card.days} />;
    case "merge":
      return <MergeCard card={card} mix={card.mix} />;
    case "plugin":
      return <PluginCard card={card} screen={card.screen} />;
  }
}

/** What an agent can build, said where the cards would be: the dashboard is the owner's, not a fixed report. */
function Invite({
  mainWord,
  alone,
  tasks,
}: {
  readonly mainWord: string;
  readonly alone: boolean;
  readonly tasks: string;
}) {
  return alone ? (
    <div className="flex flex-col gap-2 px-1 pt-2 text-sm">
      <p className="font-semibold text-foreground">Your dashboard</p>
      <p className="text-muted-foreground">
        Numbers about your {tasks} and merges show here as they happen. To watch anything else, ask
        the {mainWord} to build a card: it writes a small plugin and the card lands here.
      </p>
      <p className="border-border border-l-2 pl-3 text-muted-foreground text-xs">
        Try: “Build me a dashboard card that shows this week's deploys.”
      </p>
    </div>
  ) : (
    <p className="px-1 text-muted-foreground text-xs">
      Want another card? Ask the {mainWord} to build one.
    </p>
  );
}

/**
 * The dock's resident tab: cards that say how the workspace is doing, Overlord's own (tasks, the week, the merge
 * queue), each only while it has something to say, then the cards plugins draw. What waits on the owner is not here: the
 * page head's Questions button holds it. With no card, an invitation to have one built.
 */
export function Dashboard() {
  const { main, project } = useDock();
  const cards = useDashboardCards(project);
  const vocab = useQuery({ ...snapshotQuery(project), select: (s) => s.vocab }).data ?? NO_VOCAB;
  const mainWord = main === null ? word(vocab, "main-session") : main;
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-3">
      {cards.map((card) => (
        <CardOf card={card} key={card.item.ref} project={project} vocab={vocab} />
      ))}
      {cards.some((card) => card.kind === "plugin") ? null : (
        <Invite
          alone={cards.length === 0}
          mainWord={mainWord}
          tasks={word(vocab, "ticket", { many: true })}
        />
      )}
    </div>
  );
}
