/**
 * One ticket's panel, the body of the item's tab in the right dock (the Tasks page portals it there, `ItemSlot`). Its
 * second row holds its session's activity (the dot and its word), when the watcher last wrote, the button to the
 * session's chat and the ticket's actions (`TaskMenu`, the row's own menu, so the owner acts without closing it); below it the last
 * error (only when there is one, as a danger card), its status chip (`taskStatusOf`) with what ends its wait and
 * overlordd's sentence for it, the watcher's progress with its confidence as the bar's margin of error (only while the
 * `panel.section.progress` flag is on: off, the Progress fact leaves the panel, so no empty row and no gap), the
 * watcher's current summary as one clamped "Now" line, its pull requests (`TicketLinks`), its artifacts, and under them the ticket's history
 * (`TicketHistory`): every milestone and summary revision newest first, back to its creation. A held state
 * (`SubjectRow.held`) reads dimmed and marked "as of …, before it parked". Escape inside it deselects the ticket.
 */

import type { AskJson, TableTicket, TicketState, WatcherOut } from "@overlord/api/client/types.gen";
import { usePanel } from "@overlord/core/panel/context";
import { clockOf, dayLabel, dayOf } from "@overlord/core/sessions/history";
import { progressText, remainderText } from "@overlord/core/sessions/progress";
import { heldMark, type SubjectRow } from "@overlord/core/sessions/rows";
import { stalledReason } from "@overlord/core/sessions/stagnation";
import { taskStatusOf } from "@overlord/core/sessions/taskStatus";
import { useTicketArtifacts } from "@overlord/core/sessions/ticketPanel";
import type { WaitContext } from "@overlord/core/sessions/waitSentence";
import { agoPast } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { cn } from "cn";
import { MessageSquareIcon, PauseIcon, TriangleAlertIcon } from "lucide-react";
import { type Ref, useId } from "react";
import { Alert, AlertDescription, AlertTitle } from "@/components/atoms/Alert";
import { Badge } from "@/components/atoms/Badge";
import { buttonVariants } from "@/components/atoms/Button";
import { DockRow } from "@/components/atoms/DockRow";
import { Tip, Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { useFocusedRef } from "@/lib/focusedRef";
import { followInApp, type InAppLink } from "@/lib/links";
import { ActivityLabel } from "./ActivityDot";
import { AskChip } from "./AskChip";
import { NodeLine } from "./NodeLine";
import { NowLine } from "./NowLine";
import { ConfidenceInfo, ProgressBar } from "./ProgressBar";
import { TaskMenu } from "./TaskMenu";
import { TaskConditionLine, TaskStatusChip } from "./TaskStatusChip";
import { TicketHistory } from "./TicketHistory";
import { TicketLinks } from "./TicketLinks";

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
            Updated {agoPast(at, now)}
            <span className="hidden pointer-coarse:inline" data-slot="ticket-updated-clock">
              {" "}
              · {clock}
            </span>
          </time>
        }
        tabIndex={0}
      />
      <TooltipContent>{`${dayLabel(dayOf(at), now)}, ${clock}`}</TooltipContent>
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
        Artifacts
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
            <Badge variant={artifact.state === "open" ? "ok" : "secondary"}>{artifact.state}</Badge>
          </li>
        ))}
      </ul>
    </section>
  );
}

export function TicketPanel({
  row,
  asks,
  chatLink,
  ticketLink,
  ref,
  now,
  progress,
  onClose,
  waits,
}: {
  readonly row: SubjectRow;
  /** The page's wait context: the wait sentence reads its titles and clock (`waitContextOf`). */
  readonly waits: WaitContext;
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
  const status = taskStatusOf(row, waits);
  const stalled = stalledReason(ticket);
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
              <span>Not started yet</span>
            ) : (
              <a
                aria-label={`Open chat with ${ticket.session}`}
                className={cn(buttonVariants({ size: "xs", variant: "outline" }))}
                href={chatLink.href}
                onClick={(event) => followInApp(event, chatLink.follow)}
              >
                <MessageSquareIcon aria-hidden="true" />
                Open chat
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
                      Stalled
                    </Badge>
                  }
                />
                <TooltipContent>{stalled}</TooltipContent>
              </Tooltip>
            )}
            {watcher?.stale === true ? (
              <Tip text="Watcher behind or failing">
                <span className="inline-flex min-w-0 items-center gap-1 text-warn">
                  <TriangleAlertIcon aria-hidden="true" className="size-3.5 shrink-0" />
                  <span className="truncate">Watcher behind or failing</span>
                </span>
              </Tip>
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
            Last state, {heldMark(ticket, now)}: nothing updates it while nobody works the{" "}
            {word(vocab, "ticket")}.
          </p>
        ) : null}
        {stalled === null ? null : (
          <p
            className="text-muted-foreground text-xs [overflow-wrap:anywhere]"
            data-slot="ticket-stalled-reason"
          >
            Stalled: {stalled}
          </p>
        )}
        {watcher?.error == null ? null : (
          <Alert className="max-h-40 shrink-0 overflow-y-auto" variant="destructive">
            <TriangleAlertIcon aria-hidden="true" />
            <AlertTitle className="text-destructive">Last error</AlertTitle>
            <AlertDescription className="basis-full whitespace-pre-wrap [overflow-wrap:anywhere]">
              {watcher.error}
            </AlertDescription>
          </Alert>
        )}
        <div className="flex min-w-0 flex-col gap-3 text-sm">
          <div className="flex min-w-0 flex-col gap-0.5" data-slot="ticket-state">
            <span className="inline-flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-0.5">
              <TaskStatusChip status={status} vocab={vocab} />
              {status.condition === null ? null : (
                <TaskConditionLine condition={status.condition} ticketLink={ticketLink} />
              )}
            </span>
            {status.detail === null ? null : (
              <span className="text-muted-foreground text-xs">{status.detail}</span>
            )}
          </div>
          {!progress || state === null ? null : (
            <div data-slot="ticket-progress">
              <ProgressLine
                state={state}
                tone={row.held ? "held" : watcher?.stale === true ? "warn" : "ok"}
              />
            </div>
          )}
          {state === null ? (
            <p className="min-w-0 text-sm" data-slot="ticket-summary">
              No state yet.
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
