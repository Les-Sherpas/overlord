/**
 * One ticket's history in its panel (design A, "Log"): the pinned facts (title, state, progress, PRs, the current
 * summary as a clamped "Now" line), then the ticket's story newest first — a day header before each day, a routine run
 * folded into one row, each entry a marker, a headline of one or two lines, its meta line and an optional details or
 * summary patch. It reads older pages as the reader nears the start, keeps the reader's place when an entry arrives
 * live and says how many did, and never scrolls sideways: every long word wraps.
 */

import type { HistoryEntry } from "@overlord/api/history/api";
import { usePanel } from "@overlord/core/panel/context";
import {
  blockSpan,
  clockOf,
  dayLabel,
  dayOf,
  freshEntries,
  type HistoryDay,
  type HistoryRow,
  historyDays,
  kindLabel,
  markerTone,
  milestoneCount,
  prOf,
  progressDelta,
  summaryPatch,
  useTicketHistory,
} from "@overlord/core/sessions/history";
import { cn } from "cn";
import {
  ArrowDownToLineIcon,
  ArrowUpIcon,
  ChevronDownIcon,
  CircleCheckIcon,
  CircleDotIcon,
  CirclePlusIcon,
  GitMergeIcon,
  GitPullRequestIcon,
  KeyRoundIcon,
  type LucideIcon,
  MessageSquareIcon,
  PauseIcon,
  PlayIcon,
  SendIcon,
  ShieldCheckIcon,
} from "lucide-react";
import {
  type CSSProperties,
  type ReactNode,
  type RefObject,
  type UIEvent,
  useCallback,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Markdown, NoImage } from "@/components/Markdown";
import { useIsMobile } from "@/components/ui/use-mobile";
import { SplitHandle, SummaryPane, useSummarySplit } from "./SummarySplit";
import { ticketHistoryText } from "./TicketHistory.i18n";
import { useClamped } from "./useClamped";

/** A reader scrolled no further than this from the top is at the newest entry: nothing is held back for them. */
const AT_TOP_PX = 8;
/** How near the end of the story the reader gets before the next older page is read. */
const LOAD_OLDER_PX = 240;

/** A line of entry text whose block wrappers take no margin, so they sit on the line they are drawn in. */
const INLINE =
  "[&_a]:underline [&_code]:rounded-sm [&_code]:bg-muted [&_code]:px-1 [&_p]:m-0 [&_p]:inline";

/** The icon each kind's marker holds; a kind this build does not know reads as a plain dot. */
const KIND_ICON: Readonly<Record<string, LucideIcon>> = {
  blocked: PauseIcon,
  closed: CircleCheckIcon,
  created: CirclePlusIcon,
  dispatched: SendIcon,
  merge_ticket: KeyRoundIcon,
  note: MessageSquareIcon,
  pr_merged: GitMergeIcon,
  pr_opened: GitPullRequestIcon,
  reassigned: SendIcon,
  review: ShieldCheckIcon,
  summary: CircleDotIcon,
  unblocked: PlayIcon,
};

/** A marker's tone as the tokens name it. */
const TONE_CLASS: Readonly<Record<string, string>> = {
  neutral: "bg-accent text-accent-foreground ring-1 ring-accent-border ring-inset",
  ok: "bg-ok-soft text-ok ring-1 ring-ok-border ring-inset",
  warn: "bg-warn-soft text-warn ring-1 ring-warn-border ring-inset",
};

/** An entry's marker: the kind's icon on its tone for a milestone, a bare dot for a routine one. */
function Marker({ entry }: { readonly entry: HistoryEntry }) {
  if (entry.tier === "routine") {
    return <span aria-hidden="true" className="mt-1.5 size-2 rounded-[1px] bg-border-strong" />;
  }
  const Icon = KIND_ICON[entry.kind] ?? CircleDotIcon;
  return (
    <span
      aria-hidden="true"
      className={cn(
        "grid size-[22px] place-items-center rounded-sm",
        TONE_CLASS[markerTone(entry)],
      )}
    >
      <Icon className="size-3" />
    </span>
  );
}

const delKey = (sentence: string) => `del:${sentence}`;
const addKey = (sentence: string) => `add:${sentence}`;

/** A summary revision's patch: dropped sentences struck through, added ones on the done tone, each labelled for a reader. */
function Patch({ entry }: { readonly entry: HistoryEntry }) {
  const patch = summaryPatch(entry);
  if (patch === null) {
    return null;
  }
  return (
    <div className="mt-1.5 flex min-w-0 flex-col gap-1 text-xs leading-relaxed">
      {patch.del.map((sentence) => (
        <p
          className="flex min-w-0 gap-2 rounded-md bg-danger-soft px-2 py-0.5 text-muted-foreground"
          key={delKey(sentence)}
        >
          <span aria-hidden="true" className="shrink-0 font-mono text-subtle-foreground">
            −
          </span>
          <span className="sr-only">{ticketHistoryText("removed")}</span>
          <span className="line-through [overflow-wrap:anywhere] [text-decoration-color:var(--danger-border)]">
            {sentence}
          </span>
        </p>
      ))}
      {patch.add.map((sentence) => (
        <div
          className="flex min-w-0 gap-2 rounded-md bg-ok-soft px-2 py-0.5 [overflow-wrap:anywhere]"
          key={addKey(sentence)}
        >
          <span aria-hidden="true" className="shrink-0 font-mono text-subtle-foreground">
            +
          </span>
          <span className="sr-only">{ticketHistoryText("added")}</span>
          <div className={cn("min-w-0", INLINE)}>
            <Markdown image={NoImage} text={sentence} />
          </div>
        </div>
      ))}
    </div>
  );
}

/** The pull request an entry names (`acme/app #12`), nothing for one that names none. */
function PrChip({ entry }: { readonly entry: HistoryEntry }) {
  const pr = prOf(entry);
  if (pr === null) {
    return null;
  }
  return (
    <span className="inline-flex min-w-0 items-center gap-1 rounded-md border border-border px-1.5 py-px text-(length:--text-2xs) text-muted-foreground">
      <GitPullRequestIcon aria-hidden="true" className="size-3 shrink-0" />
      <span className="min-w-0 truncate">
        {pr.repo} #{pr.pr}
      </span>
    </span>
  );
}

/** The meta line under an entry's headline: its kind and author, the progress move, the block span and the PR. */
function Meta({
  entry,
  now,
  entries,
  open,
  toggle,
  onToggle,
}: {
  readonly entry: HistoryEntry;
  readonly now: number;
  readonly entries: readonly HistoryEntry[];
  readonly open: boolean;
  /** Whether there is more to open: a detail, a patch, or a headline cut by its clamp. */
  readonly toggle: boolean;
  readonly onToggle: () => void;
}) {
  const delta = progressDelta(entry);
  const span = blockSpan(entry, entries, now);
  return (
    <p className="mt-0.5 flex min-w-0 flex-wrap items-center gap-x-2 gap-y-1 text-(length:--text-2xs) text-subtle-foreground">
      <span className="@min-[380px]:hidden">{clockOf(entry.at)}</span>
      <span className="min-w-0 [overflow-wrap:anywhere]">
        {kindLabel(entry.kind)}
        {entry.by ? ` · ${entry.by}` : ""}
      </span>
      {delta === "" ? null : (
        <span className="rounded-sm bg-muted px-1.5 font-semibold text-(length:--text-2xs) text-muted-foreground tabular-nums">
          {delta}
        </span>
      )}
      {span === "" ? null : (
        <span className="inline-flex items-center gap-1 rounded-sm border border-warn-border bg-warn-soft px-1.5 font-medium text-(length:--text-2xs) text-warn">
          <PauseIcon aria-hidden="true" className="size-2.5" />
          {ticketHistoryText("blocked", { span })}
        </span>
      )}
      <PrChip entry={entry} />
      {toggle ? (
        <button
          aria-expanded={open}
          className="inline-flex items-center gap-0.5 rounded-sm px-0.5 font-medium text-primary focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none pointer-coarse:min-h-11"
          onClick={onToggle}
          type="button"
        >
          {entry.kind === "summary" ? ticketHistoryText("whatChanged") : ticketHistoryText("more")}
          <ChevronDownIcon
            aria-hidden="true"
            className={cn("size-3 transition-transform", open && "rotate-180")}
          />
        </button>
      ) : null}
    </p>
  );
}

/**
 * One entry: its time, marker, headline (two lines until opened), meta line, and its details or patch once opened. A
 * legacy note too long for its headline keeps the whole of it in the details.
 */
function Entry({
  entry,
  now,
  entries,
  open,
  onToggle,
}: {
  readonly entry: HistoryEntry;
  readonly now: number;
  readonly entries: readonly HistoryEntry[];
  readonly open: boolean;
  readonly onToggle: () => void;
}) {
  const detail = entry.detail?.trim() ?? "";
  const patch = entry.kind === "summary" && summaryPatch(entry) !== null;
  const routine = entry.tier === "routine";
  const headline = useRef<HTMLDivElement>(null);
  const clamped = useClamped(headline, entry.text, open);
  return (
    <li className="flex min-w-0 gap-3 py-2">
      <span className="w-9 shrink-0 pt-0.5 text-right text-(length:--text-2xs) text-subtle-foreground tabular-nums @max-[380px]:hidden">
        {clockOf(entry.at)}
      </span>
      <span className="flex w-[22px] shrink-0 justify-center">
        <Marker entry={entry} />
      </span>
      <div className="min-w-0 flex-1">
        <div
          className={cn(
            INLINE,
            "min-w-0 text-pretty [overflow-wrap:anywhere]",
            routine ? "text-muted-foreground text-xs" : "font-medium text-sm leading-snug",
            !open && "line-clamp-2",
          )}
          ref={headline}
        >
          <Markdown image={NoImage} text={entry.text} />
        </div>
        <Meta
          entries={entries}
          entry={entry}
          now={now}
          onToggle={onToggle}
          open={open}
          toggle={detail !== "" || patch || clamped}
        />
        {!open ? null : patch ? (
          <Patch entry={entry} />
        ) : detail === "" ? null : (
          <div className="mt-1.5 min-w-0 rounded-md bg-muted px-2.5 py-1.5 text-muted-foreground text-xs leading-relaxed [overflow-wrap:anywhere]">
            <Markdown image={NoImage} text={detail} />
          </div>
        )}
      </div>
    </li>
  );
}

/** A run of routine entries folded into one row, opened in place. */
function Run({
  count,
  kinds,
  span,
  open,
  onToggle,
}: {
  readonly count: number;
  readonly kinds: string;
  readonly span: string;
  readonly open: boolean;
  readonly onToggle: () => void;
}) {
  return (
    <li className="flex min-w-0 gap-3 py-1">
      <span className="w-9 shrink-0 @max-[380px]:hidden" />
      <span className="flex w-[22px] shrink-0 justify-center">
        <span aria-hidden="true" className="mt-1.5 size-2 rounded-[1px] bg-border-strong" />
      </span>
      <button
        aria-expanded={open}
        className="inline-flex min-w-0 items-center gap-1.5 rounded-sm text-left text-(length:--text-2xs) text-subtle-foreground hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
        onClick={onToggle}
        type="button"
      >
        <ChevronDownIcon
          aria-hidden="true"
          className={cn("size-3 shrink-0 transition-transform", open && "rotate-180")}
        />
        <span className="min-w-0 [overflow-wrap:anywhere]">
          {ticketHistoryText("routine", { kinds, n: count, span })}
        </span>
      </button>
    </li>
  );
}

/** One row of a day: an entry, or a routine run and its entries once opened. */
function Line({
  row,
  entries,
  now,
  opened,
  onToggle,
}: {
  readonly row: HistoryRow;
  readonly entries: readonly HistoryEntry[];
  readonly now: number;
  readonly opened: ReadonlySet<string>;
  readonly onToggle: (key: string) => void;
}) {
  const open = opened.has(row.key);
  if (row.kind === "run") {
    return (
      <>
        <Run
          count={row.entries.length}
          kinds={row.kinds}
          onToggle={() => onToggle(row.key)}
          open={open}
          span={row.span}
        />
        {!open
          ? null
          : row.entries.map((entry) => (
              <Entry
                entries={entries}
                entry={entry}
                key={entry.id}
                now={now}
                onToggle={() => onToggle(`e:${entry.id}`)}
                open={opened.has(`e:${entry.id}`)}
              />
            ))}
      </>
    );
  }
  return (
    <Entry
      entries={entries}
      entry={row.entry}
      now={now}
      onToggle={() => onToggle(row.key)}
      open={open}
    />
  );
}

/**
 * One day: its header, sticky while the day is on screen, then its rows. Each day is its own block so the next day's
 * header pushes this one out instead of sliding over it.
 */
function Day({
  day,
  entries,
  now,
  opened,
  onToggle,
}: {
  readonly day: HistoryDay;
  readonly entries: readonly HistoryEntry[];
  readonly now: number;
  readonly opened: ReadonlySet<string>;
  readonly onToggle: (key: string) => void;
}) {
  return (
    <li>
      <h4 className="sticky top-0 z-1 border-b border-border-faint bg-sidebar py-1.5 font-semibold text-(length:--text-2xs) text-muted-foreground max-md:top-(--history-band)">
        {dayLabel(day.day, now)}
      </h4>
      <ol>
        {day.rows.map((row) => (
          <Line
            entries={entries}
            key={row.key}
            now={now}
            onToggle={onToggle}
            opened={opened}
            row={row}
          />
        ))}
      </ol>
    </li>
  );
}

/** The newest entries the reader has not seen, over the top of the list while they are scrolled down. */
function NewPill({ count, onGo }: { readonly count: number; readonly onGo: () => void }) {
  return (
    <button
      className="pointer-events-auto flex h-7 items-center gap-1.5 rounded-sm bg-primary px-3 font-medium text-primary-foreground text-xs shadow-md focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
      onClick={onGo}
      type="button"
    >
      <ArrowUpIcon aria-hidden="true" className="size-3.5" />
      {ticketHistoryText("newEntries", { n: count })}
    </button>
  );
}

/**
 * What the history header says above the list: the counts, and the way back to the first entry. On a phone it is a band
 * between two rules, stuck to the top of the panel's one scroller.
 */
function HistoryHead({
  band,
  headingId,
  entries,
  milestones,
  more,
  onStart,
}: {
  readonly band: RefObject<HTMLDivElement | null>;
  readonly headingId: string;
  readonly entries: number;
  readonly milestones: number;
  /** Older pages are not read yet: the counts are of what is loaded, so they read "50+". */
  readonly more: boolean;
  readonly onStart: () => void;
}) {
  const plus = more ? "+" : "";
  return (
    <div
      className="flex shrink-0 items-center gap-2 bg-sidebar px-4 pt-2 pb-1 max-md:sticky max-md:top-0 max-md:z-2 max-md:border-border max-md:border-y max-md:py-1"
      data-slot="history-band"
      ref={band}
    >
      <h3
        className="flex min-w-0 flex-wrap items-baseline gap-x-1.5 font-semibold text-xs"
        id={headingId}
      >
        <span aria-hidden="true" className="text-primary">
          #
        </span>
        {ticketHistoryText("history")}
        <span className="font-normal text-subtle-foreground">
          {ticketHistoryText("counts", { entries, milestones, plus })}
        </span>
      </h3>
      <button
        className="ml-auto inline-flex shrink-0 items-center gap-1 rounded-md px-1.5 py-1 font-medium text-(length:--text-2xs) text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none pointer-coarse:min-h-11"
        onClick={onStart}
        type="button"
      >
        <ArrowDownToLineIcon aria-hidden="true" className="size-3.5" />
        {ticketHistoryText("jumpToStart")}
      </button>
    </div>
  );
}

/**
 * What the list says at its two ends: still reading, a failed read and its retry, empty, the story's start, and older
 * pages on the way.
 */
function Foot({
  loading,
  error,
  onRetry,
  empty,
  atStart,
  first,
  now,
  loadingOlder,
}: {
  readonly loading: boolean;
  readonly error: boolean;
  readonly onRetry: () => void;
  readonly empty: boolean;
  readonly atStart: boolean;
  readonly first: HistoryEntry | undefined;
  readonly now: number;
  readonly loadingOlder: boolean;
}) {
  if (loading) {
    return <p className="py-4 text-muted-foreground text-xs">{ticketHistoryText("reading")}</p>;
  }
  if (error) {
    return (
      <p className="flex flex-wrap items-center gap-2 py-4 text-muted-foreground text-xs">
        {empty ? ticketHistoryText("readFailed") : ticketHistoryText("readOlderFailed")}
        <button
          className="rounded-sm px-0.5 font-medium text-primary focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none pointer-coarse:min-h-11"
          onClick={onRetry}
          type="button"
        >
          {ticketHistoryText("retry")}
        </button>
      </p>
    );
  }
  return (
    <>
      {empty ? (
        <p className="py-4 text-muted-foreground text-xs [overflow-wrap:anywhere]">
          {ticketHistoryText("emptyHistory")}
        </p>
      ) : null}
      {atStart && first !== undefined ? (
        <p className="py-3 pl-[3.25rem] text-(length:--text-2xs) text-subtle-foreground @max-[380px]:pl-[2.125rem]">
          {ticketHistoryText("start", {
            clock: clockOf(first.at),
            day: dayLabel(dayOf(first.at), now),
          })}
        </p>
      ) : null}
      {loadingOlder ? (
        <p className="py-2 text-(length:--text-2xs) text-subtle-foreground">
          {ticketHistoryText("readingOlder")}
        </p>
      ) : null}
    </>
  );
}

/**
 * The ticket's history. The pinned facts are `children`, on the card above, scrolling on their own at the height the
 * reader drags them to (`SummarySplit`); the history sits below on the sidebar surface. The list reads its newest page
 * on mount and an older one as the reader nears the end, and a live entry slides in at the top. A reader scrolled down
 * keeps their place (the height the prepended entries added is taken back out of the scroll position, browser scroll
 * anchoring off so it is the only correction) and reads the pill instead. On a phone the panel is one scroller, the
 * facts then the list under a History band that sticks: two on a short screen squeezed the facts (the last error) to a
 * line, and a handle inside one scroller would fight the scroll gesture.
 */
export function TicketHistory({
  slug,
  head,
  now,
  children,
}: {
  readonly slug: string;
  /** The snapshot's `history_head`: a new entry when it moves. */
  readonly head: number | undefined;
  readonly now: number;
  readonly children: ReactNode;
}) {
  const { project } = usePanel();
  const history = useTicketHistory(project, slug, head);
  const headingId = useId();
  const [opened, setOpened] = useState<ReadonlySet<string>>(() => new Set());
  const [pill, setPill] = useState(0);
  const phone = useIsMobile();
  const split = useSummarySplit();
  const scroller = useRef<HTMLElement | null>(null);
  // The element that scrolls holds it: the list's own on a wide screen, the whole panel's on a phone.
  const holdScroller = useCallback((el: HTMLElement | null) => {
    scroller.current = el;
  }, []);
  const holdPanel = useCallback(
    (el: HTMLDivElement | null) => {
      split.panel.current = el;
      if (phone) {
        scroller.current = el;
      }
    },
    [split.panel, phone],
  );
  const newestSeen = useRef<number | null>(null);
  const height = useRef<number | null>(null);

  // A prepended entry: keep a reader who is scrolled down where they were, and count what they have not seen. An older
  // page read at the end adds nothing above them, so it neither moves them nor counts.
  useLayoutEffect(() => {
    const el = scroller.current;
    const gained = el === null || height.current === null ? 0 : el.scrollHeight - height.current;
    const fresh = freshEntries(history.entries, newestSeen.current).length;
    if (el !== null && el.scrollTop > AT_TOP_PX && fresh > 0) {
      el.scrollTop += gained;
      setPill((n) => n + fresh);
    }
    if (history.entries.length > 0) {
      newestSeen.current = Math.max(newestSeen.current ?? 0, ...history.entries.map((e) => e.id));
    }
    height.current = el?.scrollHeight ?? null;
  });

  const toggle = (key: string) =>
    setOpened((before) => {
      const next = new Set(before);
      if (next.has(key)) {
        next.delete(key);
      } else {
        next.add(key);
      }
      return next;
    });
  const end = () => {
    const el = scroller.current;
    if (el !== null) {
      el.scrollTop = el.scrollHeight;
      history.older();
    }
  };
  const onScroll = (event: UIEvent<HTMLElement>) => {
    const el = event.currentTarget;
    if (el.scrollTop <= AT_TOP_PX) {
      setPill(0);
    }
    if (el.scrollHeight - el.scrollTop - el.clientHeight < LOAD_OLDER_PX) {
      history.older();
    }
  };
  const days = historyDays(history.entries);
  const first = history.entries[history.entries.length - 1];
  return (
    <div
      className="flex min-h-0 flex-1 flex-col bg-sidebar max-md:overflow-y-auto max-md:[overflow-anchor:none]"
      data-slot="ticket-scroller"
      onScroll={phone ? onScroll : undefined}
      ref={holdPanel}
      style={{ "--history-band": `${split.bandHeight}px` } as CSSProperties}
    >
      <SummaryPane phone={phone} split={split}>
        {children}
      </SummaryPane>
      {phone ? null : <SplitHandle split={split} />}
      <HistoryHead
        band={split.band}
        entries={history.entries.length}
        headingId={headingId}
        milestones={milestoneCount(history.entries)}
        more={!history.atStart && history.entries.length > 0}
        onStart={end}
      />
      <div className="relative flex min-h-40 flex-1 flex-col max-md:flex-none">
        <div
          className="pointer-events-none absolute inset-x-0 top-1 z-2 flex justify-center max-md:sticky max-md:top-[calc(var(--history-band)+0.25rem)] max-md:h-0"
          role="status"
        >
          {pill === 0 ? null : (
            <NewPill
              count={pill}
              onGo={() => {
                if (scroller.current !== null) {
                  scroller.current.scrollTop = 0;
                }
                setPill(0);
              }}
            />
          )}
        </div>
        <section
          aria-labelledby={headingId}
          className="@container min-h-0 flex-1 overflow-y-auto px-4 pb-4 outline-none [overflow-anchor:none] focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset max-md:flex-none max-md:overflow-visible"
          onKeyDown={(event) => {
            const el = scroller.current;
            if (el === null || event.target !== event.currentTarget) {
              return;
            }
            if (event.key === "Home") {
              event.preventDefault();
              el.scrollTop = 0;
              setPill(0);
            } else if (event.key === "End") {
              event.preventDefault();
              end();
            }
          }}
          onScroll={phone ? undefined : onScroll}
          ref={phone ? undefined : holdScroller}
          // A long history scrolls by keyboard only from a focusable region (axe scrollable-region-focusable); on a
          // phone the list does not scroll on its own, the whole panel does.
          tabIndex={phone ? undefined : 0}
        >
          {history.loading || days.length === 0 ? null : (
            <ol>
              {days.map((day) => (
                <Day
                  day={day}
                  entries={history.entries}
                  key={day.key}
                  now={now}
                  onToggle={toggle}
                  opened={opened}
                />
              ))}
            </ol>
          )}
          <Foot
            atStart={history.atStart}
            empty={history.entries.length === 0}
            error={history.error !== null}
            first={first}
            loading={history.loading}
            loadingOlder={history.loadingOlder}
            now={now}
            onRetry={history.retry}
          />
        </section>
      </div>
    </div>
  );
}
