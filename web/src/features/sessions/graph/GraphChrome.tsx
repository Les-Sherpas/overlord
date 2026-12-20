import type { Vocab } from "@overlord/api/vocab";
import {
  GRAPH_GROUPS,
  type GraphGroup,
  graphGroupOf,
  type TaskGraph,
  type TaskGraphEdgeKind,
  type TaskGraphTask,
} from "@overlord/core/sessions/taskGraph";
import { TASK_STATUSES, taskStatusOf, taskStatusShort } from "@overlord/core/sessions/taskStatus";
import { word } from "@overlord/core/vocab";
import { ChevronDownIcon, CircleHelpIcon } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/atoms/Button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/atoms/Popover";
import { ToggleGroup, ToggleGroupItem } from "@/components/atoms/ToggleGroup";
import { TaskStatusChip } from "../TaskStatusChip";
import type { WaitContext } from "@overlord/core/sessions/waitSentence";
import { reasonOf } from "./GraphCard";
import { type DotLook, EDGE_DASH, LOOK_FILL, LOOK_STROKE, lookOf } from "./graphLook";

const LOOKS: readonly DotLook[] = ["danger", "warn", "ok", "info", "muted", "hollow"];

/** Each dot colour with the chip words it stands for ("stuck · failing"), so the key and the chips agree. */
function dotKey(vocab: Vocab): { readonly look: DotLook; readonly label: string }[] {
  return LOOKS.map((look) => ({
    label: TASK_STATUSES.filter((k) => k !== "done" && lookOf(k) === look)
      .map((k) => taskStatusShort(k, vocab).toLowerCase())
      .join(" · "),
    look,
  }));
}

const EDGE_KEY: readonly { readonly kind: TaskGraphEdgeKind; readonly label: string }[] = [
  { kind: "depends", label: "waits on" },
  { kind: "merges", label: "merges after" },
  { kind: "continues", label: "continues" },
];

const GROUP_WORDS: Readonly<Record<GraphGroup, string>> = {
  files: "Shared files",
  project: "Project",
  repo: "Repository",
};

/** The Group by control: what the graph clusters its tasks by. `Project` is offered once the API serves projects. */
export function GraphGroupBy({
  group,
  onGroup,
  hasProjects,
}: {
  readonly group: GraphGroup;
  readonly onGroup: (group: GraphGroup) => void;
  readonly hasProjects: boolean;
}) {
  return (
    <div className="flex items-center gap-2">
      <span className="text-xs text-muted-foreground" id="graph-group-label">
        Group by
      </span>
      <ToggleGroup
        aria-labelledby="graph-group-label"
        onValueChange={(next) => {
          const g = graphGroupOf(next[0]);
          if (g !== null) {
            onGroup(g);
          }
        }}
        size="sm"
        spacing={1}
        value={[group]}
        variant="button"
      >
        {GRAPH_GROUPS.filter((g) => g !== "project" || hasProjects).map((g) => (
          <ToggleGroupItem
            className="pointer-coarse:h-11 pointer-coarse:min-w-11"
            key={g}
            value={g}
          >
            {GROUP_WORDS[g]}
          </ToggleGroupItem>
        ))}
      </ToggleGroup>
    </div>
  );
}

/** The graph's key behind a `?` button: state dots, rings, dot size and edge kinds. Only tasks are drawn; waits live in the task cards. */
export function GraphLegend({ vocab }: { readonly vocab: Vocab }) {
  return (
    <Popover>
      <PopoverTrigger
        render={
          <Button aria-label="Legend" size="icon-sm" title="Legend" variant="outline">
            <CircleHelpIcon />
          </Button>
        }
      />
      <PopoverContent align="end" className="w-80" id="graph-legend">
        <div className="flex flex-col gap-2 text-xs text-muted-foreground">
          <ul className="flex flex-col gap-1">
            {dotKey(vocab).map((d) => (
              <li className="flex items-center gap-1.5" key={d.label}>
                <svg aria-hidden="true" className="size-3 shrink-0" viewBox="-6 -6 12 12">
                  <circle r="4.5" style={dotStyle(d.look)} />
                </svg>
                {d.label}
              </li>
            ))}
            <li className="flex items-center gap-1.5">
              <svg aria-hidden="true" className="size-3.5 shrink-0" viewBox="-8 -8 16 16">
                <circle r="5" style={dotStyle("hollow")} />
                <circle fill="none" r="7" stroke="var(--destructive)" strokeWidth="1.5" />
              </svg>
              down · stuck
            </li>
            <li className="flex items-center gap-1.5">
              <svg aria-hidden="true" className="size-3.5 shrink-0" viewBox="-8 -8 16 16">
                <circle r="5" style={dotStyle("hollow")} />
                <circle
                  fill="none"
                  r="7"
                  stroke="var(--warn)"
                  strokeDasharray="2 2"
                  strokeWidth="1.5"
                />
              </svg>
              asking you
            </li>
            <li>size = {word(vocab, "ticket", { many: true })} it holds up</li>
          </ul>
          <ul className="flex flex-col gap-1 border-t pt-2">
            {EDGE_KEY.map((e) => (
              <li className="flex items-center gap-1.5" key={e.kind}>
                <svg aria-hidden="true" className="h-2 w-7 shrink-0" viewBox="0 0 28 8">
                  <path
                    d="M1 4 H23"
                    stroke="var(--muted-foreground)"
                    strokeDasharray={EDGE_DASH[e.kind]}
                    strokeLinecap={e.kind === "continues" ? "round" : "butt"}
                    strokeWidth="1.5"
                  />
                  <path d="M22 1 L27 4 L22 7 Z" fill="var(--muted-foreground)" />
                </svg>
                {e.label}
              </li>
            ))}
          </ul>
        </div>
      </PopoverContent>
    </Popover>
  );
}

/** A dot's look as inline style: the status tone's core swatch, outlined in its text colour so it reads in both themes. */
function dotStyle(look: DotLook): React.CSSProperties {
  return {
    fill: LOOK_FILL[look],
    stroke: LOOK_STROKE[look],
    strokeWidth: 1.5,
  };
}

/**
 * The tasks that need a look, loudest first, each with what it waits on: the answer to "is anything stuck" without
 * reading the graph. At rest it is the graph's dock; on a phone it folds behind a peek button.
 */
export function NeedsLook({
  tasks,
  graph,
  vocab,
  waits,
  onPick,
  phone,
}: {
  readonly tasks: readonly TaskGraphTask[];
  readonly graph: TaskGraph;
  readonly vocab: Vocab;
  readonly waits: WaitContext;
  readonly onPick: (slug: string) => void;
  readonly phone: boolean;
}) {
  const [open, setOpen] = useState(!phone);
  if (tasks.length === 0) {
    return null;
  }
  const list = (
    <ul className="grid gap-x-4 gap-y-1 md:grid-cols-2" id="graph-needs-look">
      {tasks.map((t) => (
        <li key={t.id}>
          <button
            className="flex w-full min-w-0 cursor-pointer flex-wrap items-center gap-x-2 gap-y-0.5 rounded-md px-2 py-1 text-left text-xs hover:bg-muted pointer-coarse:min-h-11"
            onClick={() => onPick(t.id)}
            type="button"
          >
            <span className="font-medium text-foreground">{t.title}</span>
            <TaskStatusChip
              status={{ ...taskStatusOf(t.row, waits), condition: null }}
              vocab={vocab}
            />
            <span className="min-w-0 basis-full truncate text-muted-foreground">
              {reasonOf(t, graph, waits) ?? ""}
            </span>
          </button>
        </li>
      ))}
    </ul>
  );
  return (
    <section aria-label="Needs a look" className="flex flex-col gap-1">
      <Button
        aria-controls="graph-needs-look"
        aria-expanded={open}
        className="w-fit"
        onClick={() => setOpen(!open)}
        size="xs"
        variant="ghost"
      >
        Needs a look · {tasks.length}
        <ChevronDownIcon className={open ? "rotate-180" : ""} />
      </Button>
      {open ? list : null}
    </section>
  );
}
