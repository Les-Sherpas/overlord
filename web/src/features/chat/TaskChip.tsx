import type { ChipTask } from "@overlord/core/chat/tasks";
import { Link, useSearch } from "@tanstack/react-router";
import { cn } from "cn";
import { ListTodoIcon } from "lucide-react";
import { Tip } from "@/components/atoms/Tooltip";
import { CHIP_INK, chipTone } from "./chipTone";

/**
 * A task a message or a card names, as an inline chip: its title then its id (none for a task from before ids).
 * Opens the task's panel beside the tasks' table, in the workspace the page reads, a done one too.
 */
export function TaskChip({ task }: { readonly task: ChipTask }) {
  const { project } = useSearch({ strict: false });
  return (
    <Tip text={`Open ${task.slug}'s panel`}>
      <Link
        className={cn(
          "inline rounded-md px-1.5 py-px [box-decoration-break:clone] hover:ring-primary/50 focus-visible:outline-2 focus-visible:outline-ring",
          chipTone({ tone: "accent" }),
          CHIP_INK.accent,
        )}
        search={{ ...(project === undefined ? {} : { project }), task: task.slug }}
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
    </Tip>
  );
}
