import type { Vocab } from "@overlord/api/vocab";
import { repoName, type TaskGraph, type TaskGraphTask } from "@overlord/core/sessions/taskGraph";
import { taskStatusOf } from "@overlord/core/sessions/taskStatus";
import type { WaitContext } from "@overlord/core/sessions/waitSentence";
import type { Ref } from "react";
import { ProgressBar } from "../ProgressBar";
import { TaskStatusChip } from "../TaskStatusChip";

/** What a task waits on, in task names rather than slugs: the card's and the needs-a-look list's second line. */
export function reasonOf(task: TaskGraphTask, graph: TaskGraph, waits: WaitContext): string | null {
  const condition = taskStatusOf(task.row, waits).condition;
  if (condition === null) {
    return null;
  }
  const waited = condition.ticket === null ? undefined : graph.byId.get(condition.ticket);
  return waited === undefined ? condition.text : `waits on ${waited.title}`;
}

/**
 * The floating card a hover or a keyboard focus shows beside a dot: the status chip, what it waits on, progress, the
 * repository, the pull request and the session. It reuses the table's chip and progress bar and takes its place from
 * `placeCard`, so it never covers the pinned dot or a lit neighbour. Pointer-transparent: it never takes the hover.
 */
export function GraphCard({
  task,
  graph,
  vocab,
  waits,
  at,
  cardRef,
}: {
  readonly task: TaskGraphTask;
  readonly graph: TaskGraph;
  readonly vocab: Vocab;
  readonly waits: WaitContext;
  readonly at: { readonly x: number; readonly y: number };
  readonly cardRef: Ref<HTMLDivElement>;
}) {
  const status = taskStatusOf(task.row, waits);
  const reason = reasonOf(task, graph, waits);
  const state = task.row.state;
  const links = task.row.subject.links;
  const pr = links.find((l) => l.pr !== null)?.pr ?? null;
  const linkedRepo = links.find((l) => l.repo !== "")?.repo;
  const repo = linkedRepo ?? (task.repo === null ? "no repo" : repoName(task.repo));
  const session = task.row.subject.session;
  return (
    <div
      className="pointer-events-none absolute top-0 left-0 z-float flex w-64 flex-col gap-1.5 rounded-lg border bg-popover p-3 text-xs text-popover-foreground shadow-md"
      data-slot="graph-card"
      ref={cardRef}
      style={{ transform: `translate(${at.x}px, ${at.y}px)` }}
    >
      <div className="text-sm font-medium text-foreground">{task.title}</div>
      <div className="flex flex-wrap items-center gap-1.5">
        <TaskStatusChip status={{ ...status, condition: null }} vocab={vocab} />
        {reason === null ? null : <span className="text-muted-foreground">{reason}</span>}
      </div>
      {state === null ? null : (
        <div className="flex items-center gap-2 text-muted-foreground">
          <ProgressBar confidence={state.confidence.value} progress={state.progress} />
        </div>
      )}
      <div className="flex flex-wrap gap-x-3 text-muted-foreground">
        <span className="[overflow-wrap:anywhere]">{repo}</span>
        {pr === null ? null : <span>#{pr}</span>}
        <span>{session === null ? "no session yet" : session}</span>
      </div>
      <div className="text-subtle-foreground">Click to pin · Esc clears</div>
    </div>
  );
}
