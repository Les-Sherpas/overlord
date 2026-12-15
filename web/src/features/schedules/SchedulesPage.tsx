import type { Snapshot } from "@overlord/api/client/types.gen";
import type { PanelLink } from "@overlord/core/panel/context";
import { cronRows } from "@overlord/core/schedules/rows";
import type { View } from "@overlord/core/table/view";
import { word } from "@overlord/core/vocab";
import { CalendarClockIcon } from "lucide-react";
import { PageHeader } from "@/components/page/PageHeader";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDataTable } from "@/features/table/useDataTable";
import { cronColumns } from "./columns";

/** The Schedules page's view with nothing in its URL: on and off, by name. */
export const SCHEDULES_VIEW: View = {
  filters: {},
  group: "state",
  q: "",
  sort: [{ desc: false, id: "name" }],
};

/**
 * The Schedules page: what the overlord runs on its own on a timer, one row per cron row — its schedule in words,
 * whether it is on, when it fires next and how its last run ended (an error said on its row) — grouped by state by
 * default. The subscription's usage is the shell's bar, under every page.
 */
export function SchedulesPage({
  snapshot,
  project,
  open,
  hrefOf,
  now,
  view,
  onView,
}: {
  readonly snapshot: Snapshot;
  readonly project: string;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
}) {
  const panel = snapshot;
  const rows = cronRows(panel.crons);
  const list = useDataTable({
    columns: cronColumns({ now }),
    defaults: {
      // The page's own order is no change of the reader's: the View button stays unlit on it.
      sort: SCHEDULES_VIEW.sort,
    },
    empty: {
      description: `Nothing runs on a timer yet. Each job the ${word(panel.vocab, "overlord")} keeps appears here, with when it runs next and how its last run ended.`,
      icon: <CalendarClockIcon />,
      title: "No schedules",
    },
    groups: [{ id: "state", label: "State" }],
    label: "Schedules",
    name: "schedules",
    noun: (n) => (n === 1 ? "schedule" : "schedules"),
    onView,
    rowId: (r) => r.name,
    rowOptions: {
      // A job whose last run failed is a loud row, as a stuck task is on Tasks.
      attention: (r) => (r.last === "error" ? "destructive" : undefined),
    },
    rows,
    toolbarOptions: {
      // On a phone the Filter button folds into View, so the title fits beside the toolbar.
      filterInView: true,
      searchLabel: "/ search schedules",
    },
    view,
  });
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={panel.vocab}>
      <div className="flex min-h-full flex-col gap-4 tabular-nums">
        <PageHeader title="Schedules" toolbar={rows.length === 0 ? undefined : list.toolbar} />
        {list.body}
      </div>
    </WorkspacePage>
  );
}
