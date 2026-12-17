import type { ChipTask } from "@overlord/core/chat/tasks";
import { Link, useSearch } from "@tanstack/react-router";
import { ListTodoIcon } from "lucide-react";
import { transcriptText } from "./transcript.i18n";

/**
 * A task a message or a card names, as an inline chip: its title then its id (none for a task from before ids).
 * Opens the task's panel beside the tasks' table, in the workspace the page reads, a done one too.
 */
export function TaskChip({ task }: { readonly task: ChipTask }) {
  const { project } = useSearch({ strict: false });
  return (
    <Link
      className="inline rounded-md bg-accent px-1.5 py-px text-accent-foreground ring-1 ring-accent-border ring-inset [box-decoration-break:clone] hover:ring-primary/50 focus-visible:outline-2 focus-visible:outline-ring"
      search={{ ...(project === undefined ? {} : { project }), task: task.slug }}
      title={transcriptText("openPanel", { slug: task.slug })}
      to="/tasks"
    >
      <ListTodoIcon aria-hidden="true" className="mr-1 inline size-3.5 align-[-0.15em]" />
      {task.title}
      {task.id === null ? null : (
        <>
          {" "}
          <span className="font-mono text-xs text-muted-foreground">#{task.id}</span>
        </>
      )}
    </Link>
  );
}
