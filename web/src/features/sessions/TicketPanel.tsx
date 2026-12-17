/**
 * One ticket's panel, the body of the item's tab in the right dock (the Tasks page portals it there, `ItemSlot`). Its
 * second row holds its session's activity (the dot and its word), when the watcher last wrote, the button to the
 * session's chat and the ticket's actions (`TaskMenu`, the row's own menu, so the owner acts without closing it); below it the last
 * error (only when there is one, as a danger card), what the ticket waits on, the state as one line (before → now:
 * reason), the watcher's progress with its confidence as the bar's margin of error (only while the
 * `panel.section.progress` flag is on: off, the Progress fact leaves the panel, so no empty row and no gap), the
 * watcher's current summary as one clamped "Now" line, its pull requests (`TicketLinks`), its artifacts, and under them the ticket's history
 * (`TicketHistory`): every milestone and summary revision newest first, back to its creation. A held state
 * (`SubjectRow.held`) reads dimmed and marked "as of …, before it parked". Escape inside it deselects the ticket.
 */

import type { AskJson, TableTicket, TicketState, WatcherOut } from "@overlord/api/client/types.gen";
import { plainLine } from "@overlord/core/markdown/plainLine";
import { usePanel } from "@overlord/core/panel/context";
import { clockOf, dayLabel, dayOf } from "@overlord/core/sessions/history";
import { progressText, remainderText } from "@overlord/core/sessions/progress";
import { heldMark, type SubjectRow } from "@overlord/core/sessions/rows";
import { stalledReason } from "@overlord/core/sessions/stagnation";
import type { StateShape } from "@overlord/core/sessions/tag";
import { stateReason, useTicketArtifacts } from "@overlord/core/sessions/ticketPanel";
import { waitingOf, waitingSentence } from "@overlord/core/sessions/waiting";
import { agoPast } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { ArrowRightIcon, MessageSquareIcon, PauseIcon, TriangleAlertIcon } from "lucide-react";
import { type Ref, useId } from "react";
import { Markdown, NoImage } from "@/components/Markdown";
import { TAP_BAND } from "@/components/tapTarget";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { buttonVariants } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { DockRow } from "@/features/dock/DockRow";
import { useFocusedRef } from "@/lib/focusedRef";
import { followInApp, type InAppLink } from "@/lib/links";
import { AskChip } from "./AskChip";
import { ActivityLabel } from "./activity";
import { NodeLine } from "./NodeBadge";
import { NowLine } from "./NowLine";
import { ConfidenceInfo, ProgressBar } from "./progress";
import { TaskMenu } from "./TaskMenu";
import { TicketHistory } from "./TicketHistory";
import { TicketLinks } from "./TicketLinks";
import { ticketPanelText } from "./TicketPanel.i18n";
import { StateTag } from "./tag";
import { PinQuestion, WaitingLine } from "./waiting";

/**
 * The state as one line: the tag before, an arrow, the tag now, then a colon and the reason, cut to the line with the
 * whole of it in a popover that hover, a tap and the keyboard open. The reason drops under the tags when they leave it
 * less than 8rem. Only the tag now when the watcher wrote no state before. On a touch screen the reason's tap area
 * reaches 44px tall past its drawn line, which keeps its height.
 */
function StateLine({
  state,
  held,
  from,
}: {
  readonly state: TicketState;
  readonly held: boolean;
  /** The state a live update just replaced: the now-chip crossfades from its chip, its reason drawn after the colon. */
  readonly from: StateShape | undefined;
}) {
  const before = state.previous_status.trim();
  const reasonText = stateReason(state);
  const reason = plainLine(reasonText);
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 whitespace-nowrap">
      {before === "" ? null : (
        <>
          <span className="inline-flex max-w-[35%] min-w-0 shrink">
            <StateTag held={held} tag={before} />
          </span>
          <ArrowRightIcon aria-hidden="true" className="size-3.5 shrink-0 text-subtle-foreground" />
          <span className="sr-only">{ticketPanelText("now")}</span>
        </>
      )}
      <span className="inline-flex max-w-[55%] min-w-0 shrink items-center gap-1.5">
        <StateTag from={from} held={held} tag={state.current_status} />
        {reason === "" ? null : (
          <span aria-hidden="true" className="shrink-0 text-muted-foreground">
            :
          </span>
        )}
      </span>
      {reason === "" ? null : (
        <span className="flex min-w-32 flex-1">
          <Popover>
            <PopoverTrigger
              openOnHover={true}
              render={
                <button
                  aria-label={ticketPanelText("reasonOf", { reason })}
                  className={`relative flex min-w-0 flex-1 cursor-default rounded-sm text-left text-muted-foreground focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none ${TAP_BAND}`}
                  data-slot="ticket-reason"
                  type="button"
                />
              }
            >
              <span className="min-w-0 truncate">{reason}</span>
            </PopoverTrigger>
            <PopoverContent
              align="start"
              aria-label={ticketPanelText("reason")}
              className="w-72 text-xs [overflow-wrap:anywhere]"
            >
              <Markdown image={NoImage} text={reasonText} />
            </PopoverContent>
          </Popover>
        </span>
      )}
    </span>
  );
}

/**
 * When the watcher last read the ticket true: its age beside the pill, the day and clock time in the tooltip, both in
 * the history's own format (`Today, Fri 15 Jan, 07:59`) so the sheet reads one clock. A touch screen has no hover, so
 * there the clock time is written out beside the age, kept on its line with it.
 */
function Updated({ at, now }: { readonly at: string; readonly now: number }) {
  const clock = clockOf(at);
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <time
            className="whitespace-nowrap rounded-sm text-muted-foreground text-xs focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
            dateTime={at}
          >
            {ticketPanelText("updated", { ago: agoPast(at, now) })}
            <span className="hidden pointer-coarse:inline" data-slot="ticket-updated-clock">
              {" "}
              · {clock}
            </span>
          </time>
        }
        tabIndex={0}
      />
      <TooltipContent>
        {ticketPanelText("updatedTooltip", { clock, day: dayLabel(dayOf(at), now) })}
      </TooltipContent>
    </Tooltip>
  );
}

/** The progress bar with its margin of error, and beside it the info icon with the watcher's reason. */
function ProgressLine({
  state,
  tone,
}: {
  readonly state: TicketState;
  readonly tone: "ok" | "warn" | "held";
}) {
  const { progress, confidence } = state;
  const remainder = remainderText(state.remaining, state.remaining_minutes);
  return (
    <span className="flex w-full min-w-0 flex-col gap-0.5">
      <span className="flex w-full min-w-0 items-center gap-1">
        <Tooltip>
          <TooltipTrigger
            render={
              <span className="flex min-w-0 flex-1">
                <ProgressBar
                  className="w-auto min-w-0 flex-1 shrink"
                  rootClassName="w-full"
                  confidence={confidence.value}
                  progress={progress}
                  tone={tone}
                />
              </span>
            }
          />
          <TooltipContent>{progressText(progress, confidence.value)}</TooltipContent>
        </Tooltip>
        <ConfidenceInfo
          confidence={confidence.value}
          progress={progress}
          reason={confidence.reason}
        />
      </span>
      {remainder === "" ? null : (
        // Cut to its line beside a pointer that can hover; on a phone or a touch screen it wraps, read in full.
        <span
          className="min-w-0 truncate text-muted-foreground text-xs max-md:whitespace-normal pointer-coarse:whitespace-normal"
          data-slot="ticket-remaining"
        >
          {remainder}
        </span>
      )}
    </span>
  );
}

/**
 * The ticket's artifacts (spec §2), newest first, each with its state; each opens in the dock's Artifacts tab. Outside the
 * shell (a page drawn alone) there is no tab to open them in, so the row is not drawn.
 */
function artifactVariant(state: string) {
  return state === "open" ? "ok" : "secondary";
}

function TicketArtifacts({ slug }: { readonly slug: string }) {
  const dock = useDockOrNull();
  const { project } = usePanel();
  const artifacts = useTicketArtifacts(project, slug, dock !== null);
  if (dock === null || artifacts === undefined || artifacts.length === 0) {
    return null;
  }
  return (
    <section className="flex min-w-0 flex-col gap-1">
      <h3 className="font-semibold text-xs">
        <span aria-hidden="true" className="mr-1.5 text-primary">
          #
        </span>
        {ticketPanelText("artifacts")}
      </h3>
      <ul className="flex min-w-0 flex-col gap-1">
        {artifacts.map((artifact) => (
          <li className="flex min-w-0 items-center gap-2" key={artifact.id}>
            <button
              className="min-w-0 truncate rounded-sm text-left font-medium text-primary underline-offset-2 hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
              onClick={() => dock.openArtifact(artifact.id)}
              type="button"
            >
              {artifact.title}
            </button>
            <Badge variant={artifactVariant(artifact.state)}>{artifact.state}</Badge>
          </li>
        ))}
      </ul>
    </section>
  );
}

export function TicketPanel({
  row,
  from,
  asks,
  chatLink,
  ticketLink,
  ref,
  now,
  progress,
  onClose,
}: {
  readonly row: SubjectRow;
  /** The state a live update just replaced, while its change is fresh: the State chip crossfades from it. */
  readonly from?: StateShape | undefined;
  /** The workspace's pending asks: the task menu offers to answer its session's. */
  readonly asks: readonly AskJson[];
  /** The ticket's session chat; null for a ticket with no session. */
  readonly chatLink: InAppLink | null;
  /** Another ticket's panel as a link, by slug: the ticket this one waits behind. */
  readonly ticketLink: (slug: string) => InAppLink;
  readonly ref: Ref<HTMLElement>;
  readonly now: number;
  /** Whether the `panel.section.progress` flag is on: off leaves the Progress fact out of the panel. */
  readonly progress: boolean;
  /** Deselects the ticket (Escape inside the panel). */
  readonly onClose: () => void;
}) {
  const { vocab } = usePanel();
  const titleId = useId();
  const ticket: TableTicket = row.subject;
  const watcher: WatcherOut | undefined = ticket.watcher;
  const state = row.state;
  const waiting = waitingOf(row);
  const stalled = stalledReason(ticket);
  let progressTone: "held" | "warn" | "ok" = watcher?.stale === true ? "warn" : "ok";
  if (row.held) {
    progressTone = "held";
  }
  // The panel is portaled into the dock once its host exists, after the page's own focus effect ran: it takes the
  // focus as it mounts (a row swapped in is a new mount, keyed by slug), so Escape and its actions answer at once.
  const focused = useFocusedRef(ref);
  return (
    <section
      aria-labelledby={titleId}
      className="flex min-h-0 flex-1 flex-col outline-none"
      onKeyDown={(event) => {
        const inside = event.target instanceof Node && event.currentTarget.contains(event.target);
        if (event.key === "Escape" && inside && !event.defaultPrevented) {
          event.preventDefault();
          onClose();
        }
      }}
      ref={focused}
      tabIndex={-1}
    >
      <DockRow
        actions={
          <>
            {chatLink === null ? (
              <span>{ticketPanelText("notStarted")}</span>
            ) : (
              <a
                aria-label={ticketPanelText("openChatWith", { session: ticket.session ?? "" })}
                className={cn(buttonVariants({ size: "xs", variant: "outline" }))}
                href={chatLink.href}
                onClick={(event) => followInApp(event, chatLink.follow)}
              >
                <MessageSquareIcon aria-hidden="true" />
                {ticketPanelText("openChat")}
              </a>
            )}
            <TaskMenu asks={asks} ticket={ticket} />
          </>
        }
        facts={
          <>
            <AskChip row={row} />
            <ActivityLabel activity={row.activity} incident={row.incident} vocab={vocab} />
            {watcher?.last_ok == null ? null : <Updated at={watcher.last_ok} now={now} />}
            {stalled === null ? null : (
              <Tooltip>
                <TooltipTrigger
                  render={
                    <Badge data-slot="ticket-stalled" tabIndex={0} variant="secondary">
                      {ticketPanelText("stalled")}
                    </Badge>
                  }
                />
                <TooltipContent>{stalled}</TooltipContent>
              </Tooltip>
            )}
            {watcher?.stale === true ? (
              <span
                className="inline-flex min-w-0 items-center gap-1 text-warn"
                title={ticketPanelText("watcherStale")}
              >
                <TriangleAlertIcon aria-hidden="true" className="size-3.5 shrink-0" />
                <span className="truncate">{ticketPanelText("watcherStale")}</span>
              </span>
            ) : null}
          </>
        }
      />
      <TicketHistory head={ticket.history_head} now={now} slug={ticket.slug}>
        <div className="flex flex-col gap-1">
          <p className="text-muted-foreground text-xs">
            {word(vocab, "ticket", { sentence: true })} {ticket.id ?? ticket.slug}
          </p>
          <h2 className="text-pretty font-semibold text-lg [overflow-wrap:anywhere]" id={titleId}>
            {ticket.title}
          </h2>
        </div>
        {row.node === null ? null : <NodeLine node={row.node} now={now} />}
        {row.held ? (
          <p className="inline-flex items-center gap-1.5 text-muted-foreground text-xs">
            <PauseIcon aria-hidden="true" className="size-3.5 shrink-0" />
            {ticketPanelText("held", {
              mark: heldMark(ticket, now),
              ticket: word(vocab, "ticket"),
            })}
          </p>
        ) : null}
        {stalled === null ? null : (
          <p
            className="text-muted-foreground text-xs [overflow-wrap:anywhere]"
            data-slot="ticket-stalled-reason"
          >
            {ticketPanelText("stalledReason", { reason: stalled })}
          </p>
        )}
        {watcher?.error == null ? null : (
          <Alert className="max-h-40 shrink-0 overflow-y-auto" variant="destructive">
            <TriangleAlertIcon aria-hidden="true" />
            <AlertTitle className="text-destructive">{ticketPanelText("lastError")}</AlertTitle>
            <AlertDescription className="basis-full whitespace-pre-wrap [overflow-wrap:anywhere]">
              {watcher.error}
            </AlertDescription>
          </Alert>
        )}
        <div className="flex min-w-0 flex-col gap-3 text-sm">
          <div className="min-w-0 text-pretty [overflow-wrap:anywhere]" data-slot="ticket-state">
            {state === null ? "—" : <StateLine from={from} held={row.held} state={state} />}
          </div>
          {waiting === null ? null : waiting.note === undefined ? (
            <div className="flex min-w-0 flex-col gap-0.5" data-slot="ticket-waiting">
              <WaitingLine ticketLink={ticketLink} waiting={waiting} />
              <span className="text-muted-foreground text-xs">{waitingSentence(waiting)}</span>
            </div>
          ) : (
            <PinQuestion
              detail={waitingSentence(waiting)}
              note={waiting.note}
              noteBody={waiting.note_body}
              ticketLink={ticketLink}
              waiting={waiting}
            />
          )}
          {!progress || state === null ? null : (
            <div data-slot="ticket-progress">
              <ProgressLine state={state} tone={progressTone} />
            </div>
          )}
          {state === null ? (
            <p className="min-w-0 text-sm" data-slot="ticket-summary">
              {ticketPanelText("noState")}
            </p>
          ) : (
            <NowLine held={row.held} summary={state.summary} />
          )}
          <TicketLinks allMerged={ticket.all_merged} links={ticket.links} />
          <TicketArtifacts slug={ticket.slug} />
        </div>
      </TicketHistory>
    </section>
  );
}
