import type { Vocab } from "@overlord/api/vocab";
import { plainLine } from "@overlord/core/markdown/plainLine";
import { attentionOf } from "@overlord/core/sessions/attention";
import { ciFailed, ciRunning } from "@overlord/core/sessions/ciProgress";
import { linkDetail, linkEndedUnmerged } from "@overlord/core/sessions/links";
import { progressText } from "@overlord/core/sessions/progress";
import { heldAt, heldMark, type PanelRow, type SubjectRow } from "@overlord/core/sessions/rows";
import { stalledReason } from "@overlord/core/sessions/stagnation";
import { isOpen } from "@overlord/core/sessions/status";
import { taskStatusOf } from "@overlord/core/sessions/taskStatus";
import type { WaitContext } from "@overlord/core/sessions/waitSentence";
import { agoPast } from "@overlord/core/time";
import { word } from "@overlord/core/vocab";
import { TriangleAlertIcon } from "lucide-react";
import { Badge } from "@/components/atoms/Badge";
import { Tip, Tooltip, TooltipContent, TooltipTrigger } from "@/components/atoms/Tooltip";
import type { InAppLink } from "@/lib/links";
import { ActivityDot } from "./ActivityDot";
import { AskChip } from "./AskChip";
import { BlockedByChain } from "./BlockedByChain";
import { CiProgress } from "./CiProgress";
import { NodeBadge } from "./NodeBadge";
import { ProgressBar } from "./ProgressBar";
import { TaskConditionLine, TaskStatusChip } from "./TaskStatusChip";

/*
 * The Tasks table's one wide cell, state first (Direction B, docs/reports/tasks-page-design/directions.html):
 *
 *   state line   ask chip · status chip · why it waits (clipped) ········ meter
 *   title        activity dot · title · stalled / project / node badges
 *   summary      when the watcher wrote · what it summed up (two lines at most)
 *   checks line  each running or failed CI · what its merge slot waits behind
 *
 * Every line has one height (the state line 24px, the ask chip's; the title 20px; the summary 16px a line; the checks
 * line 20px), and each line clips rather than wraps under itself, so rows scan at one rhythm. Only the title and the
 * summary are inside the row's link (`TaskCell`); the state line and the checks line carry controls of their own (the
 * ask chip, the status chip's tooltip, the wait's task link, the CI buttons), so they are the column's `primaryAbove`
 * and `primaryBelow` (`features.ts`), drawn beside the link, never inside it.
 */

/**
 * The part of the cell inside the row's link: its session's activity as a dot before the title, the title in full (it
 * wraps, never cuts), then muted what the watcher last summed up, led by when it did, two lines at most: the summary is
 * the line that yields, the age leads it so it always shows. Both lines start past the dot. A held summary
 * (`SubjectRow.held`) reads dimmed, led by its time "as of …", with when and what stopped it on hover. A stalled task
 * gets a small chip after the title, its reason on hover; a task in a project its title as an outline chip, the word
 * for project on hover; a task on a node that node's badge.
 */
export function TaskCell({
  row,
  now,
  vocab,
  projectTitles,
}: {
  readonly row: SubjectRow;
  readonly now: number;
  readonly vocab: Vocab;
  readonly projectTitles: ReadonlyMap<string, string>;
}) {
  const project = row.subject.project ?? null;
  const summary = plainLine(row.state?.summary ?? "");
  const at = summary === "" ? null : (row.subject.watcher?.last_ok ?? null);
  const stalled = stalledReason(row.subject);
  const ageWord =
    at === null
      ? ""
      : row.held
        ? `as of ${agoPast(heldAt(row.subject), now)}`
        : `updated ${agoPast(at, now)}`;
  return (
    <span className="flex min-w-0 items-start gap-2" data-slot="task-cell">
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="flex min-w-0 flex-wrap items-start gap-x-1.5 gap-y-1 leading-5">
          <span className="min-w-0 font-medium [overflow-wrap:anywhere]">{row.subject.title}</span>
          {stalled === null ? null : (
            <Badge data-slot="task-stalled" title={stalled} variant="secondary">
              Stalled
            </Badge>
          )}
          {project === null ? null : (
            <Badge
              data-slot="task-project"
              title={`${word(vocab, "ticket-project", { sentence: true })}: ${projectTitles.get(project) ?? project}`}
              variant="outline"
            >
              {projectTitles.get(project) ?? project}
            </Badge>
          )}
          {row.node === null ? null : <NodeBadge node={row.node} />}
        </span>
        {/* An empty summary keeps its line (a no-break space), so every row's title sits at one height. */}
        <Tip text={summary === "" ? undefined : summary}>
          <span
            className={`line-clamp-2 min-w-0 text-xs leading-4 text-muted-foreground ${row.held ? "italic" : ""}`}
          >
            {at === null ? null : (
              <Tip text={row.held ? `Last state, ${heldMark(row.subject, now)}` : undefined}>
                <span className="text-subtle-foreground tabular-nums">{ageWord} · </span>
              </Tip>
            )}
            {summary === "" ? "\u00a0" : summary}
          </span>
        </Tip>
      </span>
      {/* After the title in the DOM, so a screen reader names the task before its session's activity; drawn first. */}
      <ActivityDot
        activity={row.activity}
        className="order-first mt-1.5"
        incident={row.incident}
        stuck={attentionOf(row) === "warn"}
        vocab={vocab}
      />
    </span>
  );
}

/**
 * The watcher's progress as the state line's meter: the bar and its percentage, warn-toned when the watcher is behind or
 * failing, grey while held; when it last wrote, the confidence and its last error on hover. Nothing for a row with no
 * state yet (its status chip already says so).
 */
function TaskMeter({ row, now }: { readonly row: SubjectRow; readonly now: number }) {
  const state = row.state;
  const watcher = row.subject.watcher;
  if (state === null || watcher === undefined) {
    return null;
  }
  return (
    <Tooltip>
      <TooltipTrigger
        render={
          <span
            className="inline-flex shrink-0 items-center text-xs text-muted-foreground"
            data-slot="task-meter"
          >
            <ProgressBar
              confidence={state.confidence.value}
              progress={state.progress}
              tone={row.held ? "held" : watcher.stale ? "warn" : "ok"}
              // The percentage keeps one width (`100%` too), so the meters line up down the table.
              rootClassName="[&>[aria-hidden]]:w-[4ch] [&>[aria-hidden]]:text-right"
              trackClassName="w-14 border border-border"
            />
          </span>
        }
      />
      <TooltipContent>
        <span className="flex max-w-xs flex-col gap-0.5">
          {row.held ? (
            <span>Last state, {heldMark(row.subject, now)}</span>
          ) : watcher.last_ok === null ? null : (
            <span>Updated {agoPast(watcher.last_ok, now)}</span>
          )}
          <span>{progressText(state.progress, state.confidence.value)}</span>
          {state.confidence.reason === "" ? null : <span>{state.confidence.reason}</span>}
          {watcher.error === null ? null : <span>Last error: {watcher.error}</span>}
        </span>
      </TooltipContent>
    </Tooltip>
  );
}

/**
 * The state line over the title: a pending ask first (`AskChip`, a chip that opens it), the status chip
 * (`taskStatusOf`, overlordd's facts only), why the task does not progress clipped to what fits (the whole sentence,
 * and why it cannot fire, on hover and in the panel), then at the line's end the watcher's behind-or-failing mark and,
 * with `progress` on (`panel.section.progress`), its meter. The meter sits at the end so meters align down the table.
 * `groupedByStatus`: the table is grouped by status, whose group row already names it, so the chip leaves the line.
 */
export function TaskStateLine({
  row,
  groupedByStatus,
  now,
  progress,
  ticketLink,
  vocab,
  waits,
}: {
  readonly row: PanelRow;
  readonly groupedByStatus: boolean;
  readonly now: number;
  readonly progress: boolean;
  readonly ticketLink: (slug: string) => InAppLink;
  readonly vocab: Vocab;
  readonly waits: WaitContext;
}) {
  const status = taskStatusOf(row, waits);
  return (
    <span className="flex h-6 w-full min-w-0 items-center gap-1.5 pl-4" data-slot="task-state-line">
      <AskChip row={row} />
      {groupedByStatus ? null : (
        <span className="flex min-w-0 shrink items-center">
          <TaskStatusChip status={status} vocab={vocab} />
        </span>
      )}
      <span className="min-w-0 flex-1 overflow-hidden">
        {status.condition === null ? null : (
          <TaskConditionLine condition={status.condition} singleLine ticketLink={ticketLink} />
        )}
      </span>
      {row.subject.watcher?.stale === true ? (
        <TriangleAlertIcon
          aria-label="Watcher behind or failing"
          className="size-3.5 shrink-0 text-warn"
        />
      ) : null}
      {progress ? <TaskMeter now={now} row={row} /> : null}
    </span>
  );
}

/**
 * The CI of an open task whose checks run or failed, each link's branch CI first, then its trunk CI (main CI on its
 * merge commit, the queue build of its candidate). A link closed without merging (`linkEndedUnmerged`) draws none: its
 * checks never count.
 */
function ciBars(row: PanelRow) {
  if (!isOpen(row.subject)) {
    return [];
  }
  return row.subject.links.flatMap((link) => {
    if (linkEndedUnmerged(link)) {
      return [];
    }
    const title = linkDetail(link).title;
    const branch =
      ciRunning(link.checks) || ciFailed(link.checks)
        ? [{ checks: link.checks, key: `${link.link}`, kind: "branch" as const, title }]
        : [];
    const trunk = link.trunk
      .filter((ci) => ciRunning(ci.checks) || ciFailed(ci.checks))
      .map((ci) => ({ checks: ci.checks, key: `${link.link}-${ci.kind}`, kind: ci.kind, title }));
    return [...branch, ...trunk];
  });
}

/**
 * The checks line under the summary: each running or failed CI as a one-line meter, then what the task's merge slot
 * waits behind (`BlockedByChain`), clipped to the line. Nothing when neither applies, so a quiet task's row is three
 * lines.
 */
export function TaskChecksLine({ row }: { readonly row: PanelRow }) {
  const bars = ciBars(row);
  const chain = row.subject.blocked_by ?? [];
  if (bars.length === 0 && chain.length === 0) {
    return null;
  }
  return (
    <span
      className="flex min-h-5 w-full min-w-0 items-center gap-x-3 overflow-hidden pl-4"
      data-slot="task-checks-line"
    >
      {bars.map((bar) => (
        <span className="flex min-w-0 items-center" key={bar.key}>
          <CiProgress checks={bar.checks} compact kind={bar.kind} reason={bar.title} />
        </span>
      ))}
      <span className="flex min-w-0 flex-1 items-center [&>*]:line-clamp-1">
        <BlockedByChain chain={chain} />
      </span>
    </span>
  );
}
