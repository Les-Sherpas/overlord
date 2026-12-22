import {
  type DashboardCell,
  dashboardLayoutQuery,
  useWriteDashboardLayout,
} from "@overlord/api/dashboard/layout";
import { type Lens, useRemoveLens } from "@overlord/api/lenses/query";
import { snapshotQuery } from "@overlord/api/snapshot";
import { NO_VOCAB, type Vocab } from "@overlord/api/vocab";
import type { DashboardCard } from "@overlord/core/dashboard/cards";
import { defaultSize, lensStatus } from "@overlord/core/dashboard/cards";
import {
  COLUMNS,
  inGrid,
  type Layout,
  MAX_SAVED_CARDS,
  repair,
  stackOrder,
} from "@overlord/core/dashboard/layout";
import type { Day, MergeMix, TaskMix } from "@overlord/core/dashboard/metrics";
import { openCount } from "@overlord/core/dashboard/metrics";
import { useDashboardCards } from "@overlord/core/dashboard/useCardItems";
import type { ScreenEntry } from "@overlord/core/plugins/registry";
import {
  LAYOUT_SPRING,
  MOTION_DURATION_S,
  MOTION_EASE,
  MOTION_FAST_S,
} from "@overlord/core/tokens/motion";
import { word } from "@overlord/core/vocab";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { cn } from "cn";
import { PanelRightOpenIcon, Trash2Icon } from "lucide-react";
import { AnimatePresence, m } from "motion/react";
import { useCallback, useMemo, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Legend } from "@/components/atoms/Legend";
import { ListRow } from "@/components/atoms/ListRow";
import { type BarPart, SplitBar } from "@/components/atoms/SplitBar";
import { StatLine, StatValue } from "@/components/atoms/StatLine";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/molecules/AlertDialog";
import { useAgentationOn } from "@/features/agentation/useAgentationOn";
import { useDock } from "@/features/dock/DockProvider";
import { EgressAccess } from "@/features/egress/EgressAccess";
import { LensActions } from "@/features/lenses/LensActions";
import { LensFrame } from "@/features/lenses/LensFrame";
import { PluginFrame } from "@/features/plugins/PluginFrame";
import { SCREEN_ICONS } from "@/features/plugins/screenIcons";
import { ROW_FOCUS } from "@/lib/rowFocus";
import { Card } from "./Card";
import { ChantiersCard } from "./ChantiersCard";
import { ChromeContext, GAP_REM, ROW_UNIT_REM, useGridGestures } from "./gridChrome";
import { WeeklyCard } from "./WeeklyCard";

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
  const parts: BarPart[] = [
    { count: mix.down, label: "down", tone: "destructive" },
    { count: mix.stuck, label: "stuck", tone: "warn" },
    { count: mix.asking, label: "asking you", tone: "info" },
    { count: mix.working, label: "working", tone: "ok" },
    { count: mix.waiting, label: "waiting", tone: "subtle" },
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
      <StatLine count={open}>open</StatLine>
      <SplitBar parts={parts} />
      <Legend parts={parts} />
      {mix.trouble.length === 0 ? null : (
        <ul className="ov-list">
          {mix.trouble.map((t) => (
            <ListRow
              key={t.slug}
              lead={
                <span className={cn("shrink-0", t.down ? "text-destructive" : "text-warn")}>
                  [{t.down ? "down" : "stuck"}]
                </span>
              }
            >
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
            </ListRow>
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
      <StatLine count={closed}>
        done · <StatValue>{opened}</StatValue> opened
      </StatLine>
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
  const parts: BarPart[] = [
    { count: mix.merging, label: "merging", tone: "primary" },
    { count: mix.ready, label: "ready", tone: "ok" },
    { count: mix.preparing, label: "preparing", tone: "subtle" },
  ];
  const queued = mix.merging + mix.ready + mix.preparing;
  return (
    <Card card={card} title="Merge queue">
      <StatLine count={queued}>
        in the queue
        {mix.merged === 0 ? null : (
          <>
            {" · "}
            <StatValue>{mix.merged}</StatValue> merged
          </>
        )}
      </StatLine>
      <SplitBar parts={parts} />
      <Legend parts={parts} />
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
      flush
      actions={
        <Button
          aria-label={`Open ${screen.title} as a tab`}
          className="border-transparent bg-transparent text-muted-foreground"
          onClick={() => dock.screens.open(screen.key)}
          size="inline"
          iconOnly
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
      <PluginFrame screen={screen} surface="card" />
    </Card>
  );
}

/** A lens an agent set (`lens_set`): its HTML in the sandboxed lens frame, what its script is up to above it, and a remove in its head. */
function LensCard({
  card,
  live,
  project,
}: {
  readonly card: DashboardCard;
  readonly live: Lens;
  readonly project: string;
}) {
  const remove = useRemoveLens(project);
  const annotate = useAgentationOn(project);
  const [confirming, setConfirming] = useState(false);
  const status = lensStatus(live);
  const failed = live.script !== null && live.script.review !== "pending";
  return (
    <Card
      flush
      actions={
        <Button
          aria-label={`Remove ${live.title}`}
          className="border-transparent bg-transparent text-muted-foreground"
          disabled={remove.isPending}
          onClick={() => setConfirming(true)}
          size="inline"
          iconOnly
          title="Remove from the dashboard"
          variant="ghost"
        >
          <Trash2Icon aria-hidden="true" />
        </Button>
      }
      card={card}
      title={live.title}
    >
      {status === null ? null : (
        <p
          className={cn(
            "border-border-faint border-b px-3 py-2 text-xs",
            failed ? "text-destructive" : "text-muted-foreground",
          )}
        >
          {status}
        </p>
      )}
      {remove.isError ? (
        <p className="border-border-faint border-b px-3 py-2 text-destructive text-xs" role="alert">
          It could not be removed: {remove.error.message}
        </p>
      ) : null}
      <div className="px-3 py-2">
        <LensFrame annotate={annotate} host="dashboard" lens={live} project={project} />
        {live.actions.length === 0 ? null : (
          <div className="pt-2">
            <LensActions key={JSON.stringify(live.actions)} lens={live} project={project} />
          </div>
        )}
        <EgressAccess owner={`lens:${live.id}`} project={project} />
      </div>
      <AlertDialog onOpenChange={setConfirming} open={confirming}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Remove {live.title}?</AlertDialogTitle>
            <AlertDialogDescription>
              It leaves the dashboard{live.script === null ? "" : " and its script stops running"}.
              An agent can set it again.
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Keep it</AlertDialogCancel>
            <Button
              onClick={() => {
                remove.mutate(live.id);
                setConfirming(false);
              }}
              variant="destructive"
            >
              Remove
            </Button>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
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
    case "weekly":
      return <WeeklyCard card={card} />;
    case "merge":
      return <MergeCard card={card} mix={card.mix} />;
    case "chantiers":
      return <ChantiersCard card={card} project={project} />;
    case "lens":
      return <LensCard card={card} live={card.lens} project={project} />;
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
        the {mainWord} for a card: a simple one (a number, a table, kept fresh by a small script) it
        sets with <code className="font-mono text-xs">lens_set</code>; a bigger one, with screens,
        settings or actions, it builds as a plugin.
      </p>
      <p className="border-border border-l-2 pl-3 text-muted-foreground text-xs">
        Try: “Put a card on my dashboard that shows this week's deploys.”
      </p>
    </div>
  ) : (
    <p className="px-1 text-muted-foreground text-xs">
      Want another card? Ask the {mainWord}: it sets a simple one with{" "}
      <code className="font-mono">lens_set</code>, or builds a plugin for a bigger one.
    </p>
  );
}

/**
 * The dock's resident tab: cards that say how the workspace is doing, Overlord's own (tasks, the week, the merge
 * queue), each only while it has something to say, then the cards plugins draw. What waits on the owner is not here: the
 * page head's Questions button holds it. The cards sit on a grid of two columns the user rearranges (drag a head, pull a
 * corner, or the grip's arrow keys), kept per workspace on the server; under 28rem it is one column in the stored order.
 * A card that comes or goes fades, and the others travel to their new cells (`layout="position"`: they glide, their
 * size snaps, so nothing inside is stretched), measured only while the Dashboard is the tab shown and only when the
 * cells change. With no card, an invitation to have one built.
 */
export function Dashboard() {
  const { active, main, mode, project } = useDock();
  const { cards, dashboardLenses } = useDashboardCards(project);
  const vocab = useQuery({ ...snapshotQuery(project), select: (s) => s.vocab }).data ?? NO_VOCAB;
  const layoutQuery = dashboardLayoutQuery(project);
  const stored = useQuery(layoutQuery);
  const queryClient = useQueryClient();
  const write = useWriteDashboardLayout(project);
  const mainWord = main === null ? word(vocab, "main-session") : main;
  const gridRef = useRef<HTMLDivElement>(null);
  const narrow = mode === "sheet";
  const [said, say] = useState("");

  const byRef = useMemo(() => new Map(cards.map((card) => [card.item.ref, card])), [cards]);
  const refs = useMemo(() => cards.map((card) => card.item.ref), [cards]);
  const lensRefs = useMemo(
    () => dashboardLenses && new Set(dashboardLenses.map((lens) => `lens:${lens.id}`)),
    [dashboardLenses],
  );
  const placeCards = useCallback(
    (cells: readonly DashboardCell[] | undefined) => {
      const placed: Record<string, Layout[string]> = {};
      const reserved: DashboardCell[] = [];
      for (const cell of cells ?? []) {
        if (byRef.has(cell.ref)) {
          placed[cell.ref] = cell;
          continue;
        }
        // Hidden cards keep their cells; a lens missing from a successful inventory no longer owns one.
        if (cell.ref.startsWith("lens:") && lensRefs?.has(cell.ref) === false) {
          continue;
        }
        reserved.push(cell.col + cell.w > COLUMNS ? { ref: cell.ref, ...inGrid(cell) } : cell);
      }
      const repaired = repair(
        placed,
        refs,
        (ref) => {
          const card = byRef.get(ref);
          return card === undefined ? { h: 2, w: 1 } : defaultSize(card);
        },
        reserved,
      );
      const unplacedSaved = repaired.unplaced.flatMap((ref) => {
        const cell = placed[ref];
        return cell === undefined ? [] : [{ ref, ...inGrid(cell) }];
      });
      return { ...repaired, reserved, unplacedSaved };
    },
    [refs, byRef, lensRefs],
  );
  const layout = useMemo(() => placeCards(stored.data?.cards), [placeCards, stored.data]);

  const { chromeOf, end, move, shown } = useGridGestures({
    commit: (next, { reserved, unplacedSaved }) => {
      const cells = Object.entries(next).map(([ref, cell]) => ({ ref, ...cell }));
      // An unplaced card with a saved position keeps it; only new positions must fit the current grid.
      cells.push(...reserved, ...unplacedSaved);
      write.mutate(cells);
    },
    enabled: !narrow,
    getLayout: () => {
      // Successive inputs can arrive before React renders the last optimistic move.
      const current = queryClient.getQueryData(layoutQuery.queryKey);
      return current === stored.data ? layout : placeCards(current?.cards);
    },
    gridRef,
    layout,
    say,
  });

  const ready = !stored.isPending;
  const order = stackOrder(shown);
  const atEntryLimit =
    order.length + layout.reserved.length + layout.unplacedSaved.length >= MAX_SAVED_CARDS;
  // What moves a card: its cell, the cards around it (the one-column stack flows in order) and the column count.
  const placement = `${narrow}:${order
    .map((ref) => {
      const cell = shown[ref];
      return cell === undefined ? ref : `${ref}@${cell.col},${cell.row},${cell.w}x${cell.h}`;
    })
    .join(" ")}`;
  const travels = active === "dashboard";
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-3">
      {ready && layout.unplaced.length > 0 ? (
        <p aria-live="polite" className="px-1 text-muted-foreground text-xs">
          The dashboard has no room for {layout.unplaced.length}{" "}
          {layout.unplaced.length === 1 ? "card" : "cards"}.
          {atEntryLimit && layout.unplaced.length > layout.unplacedSaved.length
            ? ` The ${MAX_SAVED_CARDS}-card limit includes hidden cards. Removing a saved lens frees a slot.`
            : " Make space by moving or resizing cards in the dock, or by removing a lens."}
        </p>
      ) : null}
      {ready && order.length > 0 ? (
        <div
          className="grid min-w-0"
          onLostPointerCapture={end}
          onPointerCancel={end}
          onPointerMove={move}
          onPointerUp={end}
          ref={gridRef}
          style={{
            gap: `${GAP_REM}rem`,
            gridAutoRows: `${ROW_UNIT_REM}rem`,
            gridTemplateColumns: narrow ? "minmax(0, 1fr)" : "repeat(2, minmax(0, 1fr))",
          }}
        >
          <AnimatePresence initial={false}>
            {order.map((ref) => {
              const card = byRef.get(ref);
              const cell = shown[ref];
              if (card === undefined || cell === undefined) {
                return null;
              }
              return (
                <m.div
                  animate={{
                    opacity: 1,
                    transition: { duration: MOTION_DURATION_S, ease: MOTION_EASE },
                  }}
                  className="min-h-0 min-w-0"
                  exit={{ opacity: 0, transition: { duration: MOTION_FAST_S, ease: MOTION_EASE } }}
                  initial={{ opacity: 0 }}
                  key={ref}
                  layout={travels ? "position" : false}
                  layoutDependency={placement}
                  style={
                    narrow
                      ? { gridColumn: "1", gridRow: `auto / span ${cell.h}` }
                      : {
                          gridColumn: `${cell.col + 1} / span ${cell.w}`,
                          gridRow: `${cell.row + 1} / span ${cell.h}`,
                        }
                  }
                  transition={{ layout: LAYOUT_SPRING }}
                >
                  <ChromeContext.Provider value={narrow ? null : chromeOf(ref, cell)}>
                    <CardOf card={card} project={project} vocab={vocab} />
                  </ChromeContext.Provider>
                </m.div>
              );
            })}
          </AnimatePresence>
        </div>
      ) : null}
      <p aria-live="polite" className="sr-only" role="status">
        {said}
      </p>
      {ready && layout.unplaced.length === 0 && !cards.some((card) => card.kind === "plugin") ? (
        <Invite
          alone={cards.length === 0}
          mainWord={mainWord}
          tasks={word(vocab, "ticket", { many: true })}
        />
      ) : null}
    </div>
  );
}
