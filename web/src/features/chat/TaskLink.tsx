import type { TableTicket } from "@overlord/api/client/types.gen";
import { Link } from "@tanstack/react-router";
import { cn } from "cn";
import { ListTodoIcon } from "lucide-react";
import { Tip } from "@/components/atoms/Tooltip";

/** A task's title, then its id: one line the width cuts at the title's end. */
export function TaskLabel({ task }: { readonly task: Pick<TableTicket, "id" | "title"> }) {
  return (
    <>
      <span className="min-w-0 truncate">{task.title}</span>
      {task.id === null ? null : (
        <span className="shrink-0 font-mono text-muted-foreground">#{task.id}</span>
      )}
    </>
  );
}

/**
 * The task a session holds, as a link that opens its panel beside the Tasks table, in `project`: its mark, its title, then
 * its id. Under a finger the caller keeps its box at 44px.
 */
export function TaskLink({
  task,
  project,
  className,
}: {
  readonly task: Pick<TableTicket, "id" | "slug" | "title">;
  readonly project: string;
  readonly className?: string;
}) {
  return (
    <Tip text={`Open ${task.slug}'s panel`}>
      <Link
        className={cn(
          "inline-flex min-w-0 items-center gap-1.5 rounded-sm hover:underline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring",
          className,
        )}
        search={{ project, task: task.slug }}
        to="/tasks"
      >
        <ListTodoIcon aria-hidden="true" className="size-3.5 shrink-0" />
        <TaskLabel task={task} />
      </Link>
    </Tip>
  );
}
