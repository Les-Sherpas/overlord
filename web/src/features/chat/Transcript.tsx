import { type Lens, lensesQuery } from "@overlord/api/lenses/query";
import type { Citation } from "@overlord/core/chat/cite";
import type { ChatState, Spoken, ToolGroup, Turn } from "@overlord/core/chat/fold";
import { type IrcNames, IrcNamesContext, useIrcNames } from "@overlord/core/chat/ircNames";
import { type OpenRows, OpenRowsContext, openRows } from "@overlord/core/chat/openRows";
import type { Sent } from "@overlord/core/chat/outbox";
import type { HeldWindow } from "@overlord/core/chat/transcriptWindow";
import type { History } from "@overlord/core/chat/useSessionEvents";
import { useTranscriptModel } from "@overlord/core/chat/useTranscriptModel";
import {
  MOTION_DURATION_S,
  MOTION_EASE,
  MOTION_EASE_MOVE,
  MOTION_FAST_S,
} from "@overlord/core/tokens/motion";
import { useContextReading } from "@overlord/core/usage/useContextReading";
import { useQuery } from "@tanstack/react-query";
import { cn } from "cn";
import { ArrowDownIcon, ArrowUpIcon, ArrowUpToLineIcon, MessagesSquareIcon } from "lucide-react";
import { AnimatePresence, m } from "motion/react";
import type { ReactNode } from "react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Skeleton } from "@/components/atoms/Skeleton";
import { EmptyState } from "@/components/molecules/EmptyState";
import { useReading } from "@/features/reading/reading";
import { scrollBehavior } from "@/lib/motion";
import { CiteSelection } from "./CiteSelection";
import { FLASH } from "./flash";
import { Group } from "./Group";
import { LensMessage } from "./LensMessage";
import { Message } from "./Message";
import { NAV_KEY_ATTR } from "./navigator/measureLog";
import { Navigator } from "./navigator/Navigator";
import { SpinoffWindow } from "./SpinoffWindow";
import { TicketCard } from "./TicketCard";
import { Unsent } from "./Unsent";
import { useLogScrollbar } from "./useLogScrollbar";
import { userScrolls, useStickToBottom } from "./useStickToBottom";
import { useTranscriptWindow, WINDOW_ROW_ATTR, type WindowRow } from "./useTranscriptWindow";

/**
 * How much a turn pulls up under the one before it, so the one-line rows behind the conversation sit close: 4 px
 * (`-mt-7` against the log's 32 px gap) between two of them, 12 px (`-mt-5`) between one and prose. A message of the user's
 * keeps the full gap.
 */
function pullUp(turns: readonly Turn[], i: number): string {
  const [before, turn] = [turns[i - 1], turns[i]];
  if (before === undefined || turn === undefined) {
    return "";
  }
  const a = edge(before, "end");
  const b = edge(turn, "start");
  if (a === "bubble" || b === "bubble") {
    return "";
  }
  return a === "meta" && b === "meta" ? "-mt-7" : a === "meta" || b === "meta" ? "-mt-5" : "";
}

/** What touches the gap at one `side` of a turn: a one-line row, the user's message, or the session's prose. */
function edge(turn: Turn, side: "start" | "end"): "meta" | "bubble" | "prose" {
  if (turn.kind === "one") {
    const { role } = turn.row.entry;
    // A harness record (a notice, another agent's message, a compaction divider) is a one-line row: it pulls up
    // against the rows around it, never taking the gap a bubble does.
    return role === "notice" || role === "irc" || role === "compaction" ? "meta" : "bubble";
  }
  const row = side === "start" ? turn.rows[0] : turn.rows.at(-1);
  return row?.kind === "group" ? "meta" : "prose";
}

/** A floating button's way in (fade, scale 0.96 to 1, a 4 px rise) and out (shorter, half the distance). */
const FLOAT = {
  animate: { opacity: 1, scale: 1, y: 0 },
  exit: {
    opacity: 0,
    scale: 0.98,
    transition: { duration: MOTION_FAST_S, ease: MOTION_EASE_MOVE },
    y: 2,
  },
  initial: { opacity: 0, scale: 0.96, y: 4 },
  transition: { duration: MOTION_DURATION_S, ease: MOTION_EASE },
} as const;

/** Room left above a reply the view goes back to: the log's own top padding. */
const ABOVE = 24;

/** The last of `turns`, in order, whose top has reached `edge`: the one holding the view's top edge. */
function turnAt(turns: readonly HTMLElement[], edge: number): HTMLElement | undefined {
  let lo = 0;
  let hi = turns.length - 1;
  let at = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if ((turns[mid]?.getBoundingClientRect().top ?? Number.POSITIVE_INFINITY) <= edge) {
      at = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return turns[at];
}

/**
 * The session reply the view reads inside, when it is taller than the view and its start has scrolled out above: the turn
 * holding the view's top edge (`rows` holds the log's turns, in order), then its reply across that edge. `slack` is the
 * room the log keeps below its rows for the floating buttons while they show: a view that follows the end sits that much
 * higher, so the reply still counts while its end is within `slack` of the view's middle, and the buttons don't flicker
 * on and off as their room comes and goes.
 */
export function replyAbove(log: HTMLElement, rows: HTMLElement, slack = 0): HTMLElement | null {
  const edge = log.getBoundingClientRect().top;
  const turns = rows.querySelectorAll<HTMLElement>(":scope > *");
  const turn = turnAt([...turns], edge);
  for (const reply of turn?.querySelectorAll<HTMLElement>("[data-reply]") ?? []) {
    const box = reply.getBoundingClientRect();
    if (box.top < edge && box.bottom > edge + log.clientHeight / 2 - slack) {
      return box.height > log.clientHeight ? reply : null;
    }
  }
  return null;
}

type TranscriptProps = {
  readonly session: string;
  /** The workspace whose facts a ticket card reads. */
  readonly project: string;
  readonly state: ChatState;
  /** What the user sent that the agent has not echoed yet: drawn after the conversation, in the order sent. */
  readonly sent: readonly Sent[];
  readonly resend: (cid: string) => void;
  readonly dismiss: (cid: string) => void;
  /**
   * What an empty conversation says under its title, centred in the log: an invitation when the session takes messages,
   * a plain fact when it can't.
   */
  readonly empty: string;
  /** The conversation is still being read: an empty log is not yet an empty conversation, so it shows a wait. */
  readonly loading: boolean;
  /** Every group drawn open. */
  readonly details: boolean;
  /** How many messages the user has sent from this chat: each new one brings the view back to the end, following it. */
  readonly sends: number;
  /** How much of the conversation the log holds, and the way to the rest. */
  readonly history: History;
  /** Reads the page above what the log holds. */
  readonly loadEarlier: () => void;
  /**
   * Where the log was scrolled when the reader last left this conversation (read as it mounts: `useStickToBottom`), and
   * where to report the one it leaves; and its window as the last log of it left it (`useTranscriptWindow`), which this
   * one fills in turn.
   */
  readonly place?: {
    readonly top: () => number | null;
    readonly keep: (top: number | null) => void;
    readonly held: HeldWindow;
  };
};

/** A log with no place kept opens on its end. */
const opensOnEnd = (): null => null;

/** The window's view of the log's turns: each turn's key, and the keys of the rows inside it a jump may name. */
function windowRowsOf(turns: readonly Turn[]): readonly WindowRow[] {
  return turns.map((turn) => {
    if (turn.kind === "one") {
      const cite = turn.row.entry.key;
      return { citeKeys: cite == null ? [] : [cite], key: turn.row.key, navKeys: [turn.row.key] };
    }
    const said = turn.rows.filter((row) => row.kind !== "group");
    return {
      citeKeys: said.flatMap((row) => (row.entry.key == null ? [] : [row.entry.key])),
      key: turn.key,
      navKeys: said.map((row) => row.key),
    };
  });
}

/**
 * The top of a log that does not hold the whole conversation: the way to the page above, and why the log was read again
 * when the session file was rewritten under it.
 */
function Earlier({ history, load }: { readonly history: History; readonly load: () => void }) {
  return (
    <div className="flex flex-col items-center gap-2 text-center text-muted-foreground text-sm">
      {history.dropped === null ? null : (
        <p>
          The session file changed, so the conversation was read again from its latest messages.
        </p>
      )}
      {history.more ? (
        <Button
          disabled={history.loading}
          onClick={load}
          size="dense"
          title={`${history.above} lines of the session above`}
          variant="outline"
        >
          <ArrowUpIcon aria-hidden="true" data-icon="inline-start" />
          {history.loading ? "Loading earlier messages…" : "Load earlier messages"}
        </Button>
      ) : null}
      {history.error === null ? null : <p>Earlier messages didn't load: {history.error}</p>}
    </div>
  );
}

/** What every row of the log reads: which rows are open, and how its IRC lines name their two ends. */
function RowContexts({
  children,
  irc,
  open,
}: {
  readonly children: ReactNode;
  readonly irc: IrcNames;
  readonly open: OpenRows;
}) {
  return (
    <OpenRowsContext.Provider value={open}>
      <IrcNamesContext.Provider value={irc}>{children}</IrcNamesContext.Provider>
    </OpenRowsContext.Provider>
  );
}

/** A row the navigator can jump to, tinted a moment when it does. */
function Anchored({
  children,
  className,
  navKey,
}: {
  readonly children: ReactNode;
  readonly className?: string | undefined;
  readonly navKey: string;
}) {
  return (
    <div className={cn(FLASH, className)} {...{ [NAV_KEY_ATTR]: navKey }}>
      {children}
    </div>
  );
}

/**
 * One row of the session's turn: a folded group, a chat lens, a ticket card, or what it said. The turn's first
 * row `opens` it: a group's line or a reply carries the turn's start. Ask forms never reach here: they wait in the
 * head's Questions list (`asksTheOwner`).
 */
function SessionRow({
  opens,
  revised,
  project,
  row,
  session,
  streaming,
}: {
  readonly opens: boolean;
  /** The chat lenses a newer one of the same id replaced, by call id. */
  readonly revised: ReadonlySet<string>;
  readonly project: string;
  readonly row: Spoken | ToolGroup;
  readonly session: string;
  /** The keys of the messages still streaming. */
  readonly streaming: ReadonlySet<string>;
}) {
  if (row.kind === "group") {
    return <Group group={row} opens={opens} />;
  }
  const { entry } = row;
  if (entry.role === "lens" && entry.lens !== undefined) {
    return (
      <Anchored navKey={row.key}>
        <LensMessage
          entry={{ ...entry, lens: entry.lens }}
          project={project}
          revised={revised.has(entry.call?.id ?? "")}
          session={session}
        />
      </Anchored>
    );
  }
  if (entry.role === "card" && entry.card !== undefined) {
    return (
      <Anchored navKey={row.key}>
        <TicketCard card={entry.card} project={project} />
      </Anchored>
    );
  }
  return (
    <Anchored navKey={row.key}>
      <Message
        session={session}
        entry={entry}
        opens={opens}
        streaming={entry.key != null && streaming.has(entry.key)}
      />
    </Anchored>
  );
}

/** No stored chat lens: one array, so the model's memo holds while the read is pending or failed. */
const NO_LENSES: readonly Lens[] = [];

/**
 * The conversation: persisted entries, then the messages streaming live. A tool line and its result are one folded
 * call; a result whose call is out of view is drawn alone. Each run of thinking and calls between two messages folds
 * into one group, open when the user opened it, else when `details` is on; the session's groups, replies and cards
 * between two messages to it draw as one turn. An ask form is not drawn: it
 * waits in the head's Questions list, and the user's answer reads as their message. Rows are memoised: a streamed token
 * redraws the live row.
 */
export function Transcript({
  session,
  project,
  state,
  sent,
  resend,
  dismiss,
  empty,
  loading,
  details,
  sends,
  history,
  loadEarlier,
  place,
}: TranscriptProps) {
  // The chat's stored lenses: one set from a shell or a script has no `lens_set` call to draw it in place of, so the
  // model draws it where it was first set.
  const stored = useQuery(lensesQuery(project, { placement: "chat", session }));
  // A compaction running now, as the session's status reports it: the model stands a row in for one this page joined
  // after, whose start event it never saw.
  const reading = useContextReading(session, project);
  const { revised, streaming, turns } = useTranscriptModel(
    state,
    // Held back until the transcript is read: before that, a lens a call anchors would show as unanchored.
    loading ? NO_LENSES : (stored.data?.lenses ?? NO_LENSES),
    !history.more,
    reading?.compacting === true,
  );
  // An empty log reads as an empty conversation only once the transcript has been read, and its start is held; before
  // that any absence is a wait.
  const blank = turns.length === 0 && sent.length === 0 && !history.more;
  const top = history.more || history.dropped !== null || history.error !== null;
  // Rows the user opened or closed themself, at every depth, under the `details` they were chosen with: flipping it forgets them all.
  const open = useMemo(() => openRows(details), [details]);
  // IRC lines name this session and the workspace's others, never "me" or a pid.
  const irc = useIrcNames(session, project);
  const { minimapLook, navigator, width } = useReading();

  const view = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const frame = useRef<HTMLDivElement>(null);
  const [spinoff, setSpinoff] = useState<Citation | null>(null);
  // The floating buttons, while they show.
  const bar = useRef<HTMLDivElement>(null);
  // The jump button shows while the user reads above the end, the view no longer following it.
  const { away, following, scrollToEnd } = useStickToBottom(view, content, place);
  // Only the turns near the view are drawn; after `useStickToBottom`, which sets the scroll the log opens at.
  const windowRows = useMemo(() => windowRowsOf(turns), [turns]);
  const ownWindow = useRef<HeldWindow | null>(null);
  ownWindow.current ??= { anchor: null, heights: new Map() };
  const { holdPlace, measure, spans, tail } = useTranscriptWindow({
    held: place?.held ?? ownWindow.current,
    list,
    openAt: place?.top ?? opensOnEnd,
    rows: windowRows,
    view,
  });
  useLogScrollbar(view);
  // Sending a message always brings the view back to the end and follows the reply.
  const sendsSeen = useRef(sends);
  useEffect(() => {
    if (sends !== sendsSeen.current) {
      sendsSeen.current = sends;
      scrollToEnd();
    }
  }, [sends, scrollToEnd]);
  // The long reply the user reads inside, its start out of view: the way back to it shows.
  const [inside, setInside] = useState<HTMLElement | null>(null);
  // The floating buttons show while the user reads above the bottom or inside a long reply; the log keeps room for them.
  const floating = away || inside !== null;
  // The navigator's own button, bottom left, while the pane is too narrow for its column: room kept for it too.
  const [navButton, setNavButton] = useState(false);
  const padded = floating || navButton;
  // The user asks for the page above: they read at the top, and the row they read stays where it is once the page lands
  // above it.
  const earlier = useCallback(() => {
    holdPlace();
    loadEarlier();
  }, [holdPlace, loadEarlier]);
  // The minimap reads the page above to fill its column: a view following the end stays on the end.
  const fillMinimap = useCallback(() => {
    if (!following()) {
      holdPlace();
    }
    loadEarlier();
  }, [following, holdPlace, loadEarlier]);

  return (
    <RowContexts irc={irc} open={open}>
      {/* At the desk the thread keeps 40% of the window whatever sits under it (DESIGN.md rule one, `scripts/chat-room.ts`). */}
      <div className="relative flex min-h-0 flex-1 flex-col md:min-h-[40dvh]" ref={frame}>
        <div
          // A log: additions are announced once the turn settles, never per streamed token.
          aria-busy={state.busy}
          aria-label="Conversation"
          // The reading column (docs/research/chat-readability.md), shared with the composer below (`chat-column`): the
          // rows fill the pane by default (Fluid); a capped width centres them at the measure, so a side panel opening
          // narrows the margins before the lines.
          // Positioned, so its rows' offsets are their place in its content (`useTranscriptWindow`).
          className="@container chat-column relative min-h-0 min-w-0 flex-1 overflow-y-auto overscroll-none outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset scrollbar-thin text-(length:--chat-text) leading-(--chat-leading)"
          role="log"
          onScroll={(event) => {
            const rows = list.current;
            setInside(
              rows === null
                ? null
                : replyAbove(event.currentTarget, rows, bar.current?.offsetHeight ?? 0),
            );
          }}
          ref={view}
          // biome-ignore lint/a11y/noNoninteractiveTabindex: a scrolling log takes the arrow keys and Page Up/Down when focused.
          tabIndex={0}
        >
          {/* The log's rows: the view follows them as they come and grow (`useStickToBottom`). */}
          <div
            // Its bottom padding grows by the floating buttons' height while they show (their 12 px offset, a `sm`
            // button: 28 px, 44 px on a coarse pointer, and the 12 px left between them and the last row), so the log's
            // end is never under them, nor under the navigator's button, the same size at the same offset.
            className="flex h-max min-h-full flex-col gap-8 pt-6 pb-6 data-floating:pb-13 pointer-coarse:data-floating:pb-17"
            data-floating={padded ? "" : undefined}
            ref={content}
            role="none"
          >
            {top && !loading ? <Earlier history={history} load={earlier} /> : null}
            {blank && loading ? (
              <div
                aria-busy="true"
                aria-label="Loading the conversation"
                className="flex flex-col gap-6"
                role="status"
              >
                <Skeleton className="h-10 w-2/5 self-end" />
                <Skeleton className="h-24 w-4/5" />
                <Skeleton className="h-16 w-3/5" />
              </div>
            ) : blank ? (
              <EmptyState
                description={empty}
                icon={<MessagesSquareIcon aria-hidden />}
                title="No messages yet"
              />
            ) : (
              // The turns near the view (`useTranscriptWindow`), each run after a spacer as tall as the turns left out
              // before it. Each turn's box holds the log's gap above it, so its measured height is the room it takes.
              <div className="flex min-w-0 flex-col" ref={list} role="none">
                {spans.flatMap((span) => [
                  span.skip > 0 ? (
                    <div
                      aria-hidden="true"
                      key={`skip:${span.from}`}
                      style={{ height: span.skip }}
                    />
                  ) : null,
                  ...turns.slice(span.from, span.to).map((turn, offset) => {
                    const i = span.from + offset;
                    return (
                      <div
                        className={cn("flex min-w-0 flex-col", i > 0 && "pt-8")}
                        key={turn.kind === "one" ? turn.row.key : turn.key}
                        ref={measure}
                        {...{ [WINDOW_ROW_ATTR]: turn.kind === "one" ? turn.row.key : turn.key }}
                      >
                        {turn.kind === "one" ? (
                          <Anchored className={pullUp(turns, i)} navKey={turn.row.key}>
                            <Message session={session} entry={turn.row.entry} />
                          </Anchored>
                        ) : (
                          <section className={cn("flex min-w-0 flex-col gap-3", pullUp(turns, i))}>
                            {turn.rows.map((row, j) => (
                              <SessionRow
                                key={row.key}
                                opens={j === 0}
                                project={project}
                                revised={revised}
                                row={row}
                                session={session}
                                streaming={streaming}
                              />
                            ))}
                          </section>
                        )}
                      </div>
                    );
                  }),
                ])}
                {tail > 0 ? <div aria-hidden="true" style={{ height: tail }} /> : null}
              </div>
            )}
            {sent.map((one) => (
              <Unsent
                dismiss={dismiss}
                key={one.cid}
                resend={resend}
                sent={one}
                session={session}
              />
            ))}
          </div>
        </div>
        <CiteSelection frame={frame} log={view} onSpinoff={setSpinoff} />
        {spinoff === null ? null : (
          <SpinoffWindow
            frame={frame}
            key={spinoff.excerpt}
            onClose={() => setSpinoff(null)}
            project={project}
            quote={spinoff}
            session={session}
          />
        )}
        <AnimatePresence>
          {navigator === "off" ? null : (
            <Navigator
              fluid={width === "fluid"}
              frame={frame}
              key="navigator"
              session={session}
              loadEarlier={
                history.more && !history.loading && history.error === null ? fillMinimap : undefined
              }
              log={view}
              look={minimapLook}
              mode={navigator}
              onButton={setNavButton}
              project={project}
              streaming={streaming}
              turns={turns}
            />
          )}
        </AnimatePresence>
        {/* Each button fades and scales in over `MOTION_DURATION_S` and out faster; opacity alone for a reader who asked for less motion. The bar is out of the log's flow, so none of it moves the scroll. */}
        <div className="absolute bottom-3 left-1/2 flex -translate-x-1/2 gap-2" ref={bar}>
          <AnimatePresence initial={false}>
            {inside === null ? null : (
              <m.div {...FLOAT} key="start">
                <Button
                  className="rounded-md shadow-md pointer-coarse:h-11"
                  onClick={() => {
                    const log = view.current;
                    if (log !== null) {
                      userScrolls(log);
                      const edge = log.getBoundingClientRect().top;
                      log.scrollTo({
                        behavior: scrollBehavior(),
                        top: log.scrollTop + inside.getBoundingClientRect().top - edge - ABOVE,
                      });
                    }
                  }}
                  size="dense"
                  title="Back to the start of this reply"
                  variant="outline"
                >
                  <ArrowUpToLineIcon aria-hidden="true" data-icon="inline-start" />
                  Start of reply
                </Button>
              </m.div>
            )}
            {away ? (
              <m.div {...FLOAT} key="latest">
                <Button
                  className="rounded-md shadow-md pointer-coarse:h-11"
                  onClick={() => scrollToEnd(scrollBehavior())}
                  size="dense"
                  title="Jump to the latest message and follow it"
                  variant="outline"
                >
                  <ArrowDownIcon aria-hidden="true" data-icon="inline-start" />
                  Latest
                </Button>
              </m.div>
            ) : null}
          </AnimatePresence>
        </div>
      </div>
    </RowContexts>
  );
}
