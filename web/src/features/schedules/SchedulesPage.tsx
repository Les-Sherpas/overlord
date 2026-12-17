import type { ScheduleRole, Snapshot, UserSchedule } from "@overlord/api/client/types.gen";
import { type PanelLink, ticketLink } from "@overlord/core/panel/context";
import {
  NEW_SCHEDULE_ID,
  type ScheduleTableRow,
  scheduleAttention,
  scheduleRows,
} from "@overlord/core/schedules/rows";
import type { View } from "@overlord/core/table/view";
import { cn } from "cn";
import { CalendarClockIcon, PlusIcon } from "lucide-react";
import { useRef, useState } from "react";
import { PageHeader } from "@/components/page/PageHeader";
import { Callout } from "@/components/panel/Callout";
import { Button } from "@/components/ui/button";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { WorkspacePage } from "@/features/asks/WorkspacePage";
import { useDockSheet } from "@/features/dock/dockSheet";
import { ItemSlot } from "@/features/dock/tabs/ItemSlot";
import { COMPACT_ICON } from "@/features/table/compact";
import { usePanelFocus } from "@/features/table/panelParts";
import { useDataTable } from "@/features/table/useDataTable";
import type { InAppLink } from "@/lib/links";
import { scheduleColumns } from "./columns";
import { SchedulePanel } from "./SchedulePanel";
import { schedulesPageText } from "./SchedulesPage.i18n";

/** The Schedules page's view with nothing in its URL: the user's schedules, then the system's, by name. */
export const SCHEDULES_VIEW: View = {
  filters: {},
  group: "kind",
  q: "",
  sort: [
    { desc: false, id: "kind" },
    { desc: false, id: "name" },
  ],
};

/** What the page knows of `GET /api/schedules`: the user's schedules and the roles, or why they could not be read. */
export type UserSchedules = {
  readonly schedules: readonly UserSchedule[];
  readonly roles: readonly ScheduleRole[];
  /** Why they could not be read; null when they were. */
  readonly error: string | null;
  readonly retry: () => void;
};

/** The row whose panel is open beside the table, and how the page moves it: its key is `user:<name>`, `system:<name>` or `new`. */
export type SchedulePanelRoute = {
  readonly shown: string | null;
  readonly hrefOf: (id: string) => string;
  readonly show: (id: string | null) => void;
};

/**
 * The header's action: a new schedule. In a compact toolbar it is a plus in the primary tone, the one coloured icon in
 * the row; elsewhere (the empty block) the full button.
 */
function AddSchedule({ onAdd }: { readonly onAdd: () => void }) {
  return (
    <Button
      className={cn(COMPACT_ICON, "@max-3xl/toolbar:text-primary @max-3xl/toolbar:hover:bg-accent")}
      onClick={onAdd}
      size="header"
      title={schedulesPageText("add")}
    >
      <PlusIcon className="@3xl/toolbar:hidden" />
      <span className="@max-3xl/toolbar:sr-only">{schedulesPageText("add")}</span>
    </Button>
  );
}

/** The same action as the View menu's first row, where a phone reaches it; the plus keeps the primary tone. */
function AddScheduleItem({ onAdd }: { readonly onAdd: () => void }) {
  return (
    <DropdownMenuItem onClick={onAdd}>
      <PlusIcon className="text-primary" /> {schedulesPageText("addMenu")}
    </DropdownMenuItem>
  );
}

/** What stands above the System rows while the user has none of their own, with one example of what one says. */
function NoneOfYours({ onAdd }: { readonly onAdd: () => void }) {
  return (
    <div className="flex flex-col items-start gap-2 rounded-xl border border-border bg-card px-4 py-3 text-sm">
      <p>{schedulesPageText("noneOfYours")}</p>
      <p className="font-mono text-muted-foreground text-xs">{schedulesPageText("example")}</p>
      <Button onClick={onAdd} variant="outline">
        <PlusIcon /> {schedulesPageText("add")}
      </Button>
    </div>
  );
}

/**
 * The Schedules page: every timer the overlord runs. The user's own (`GET /api/schedules`: a role, a model, a cron and a
 * prompt, which dispatch a task through the normal path) come first under "Yours", then the rows the overlord keeps
 * under "System" (the snapshot's cron rows with any other action, changed in Settings → Schedules). A failed last run
 * and an agent's proposal awaiting the user are attention rows. A row opens its panel in the right dock; the add button
 * opens the form for a new schedule there. Times are the schedule's clock, Europe/Paris.
 */
export function SchedulesPage({
  snapshot,
  mine,
  project,
  open,
  hrefOf,
  now,
  view,
  onView,
  panel,
}: {
  readonly snapshot: Snapshot;
  readonly mine: UserSchedules;
  readonly project: string;
  readonly open: (link: PanelLink) => void;
  readonly hrefOf: (link: PanelLink) => string;
  readonly now: number;
  readonly view: View;
  readonly onView: (view: View) => void;
  readonly panel: SchedulePanelRoute;
}) {
  const { shown, show } = panel;
  const rows = scheduleRows(snapshot.crons, mine.schedules);
  const none = mine.schedules.length === 0 && mine.error === null && rows.length > 0;
  const [editing, setEditing] = useState<string | null>(null);
  const openRow = shown === null ? null : (rows.find((r) => r.id === shown) ?? null);
  const adding = shown === NEW_SCHEDULE_ID;
  const heading = useRef<HTMLHeadingElement>(null);
  const peek = usePanelFocus({
    drawn: openRow !== null || adding,
    fallback: heading,
    hrefOf: panel.hrefOf,
    sheet: useDockSheet(),
    shown,
  });
  const add = () => {
    setEditing(null);
    show(NEW_SCHEDULE_ID);
  };
  const edit = (id: string) => {
    setEditing(id);
    show(id);
  };
  const ticket = (slug: string): InAppLink => {
    const link = ticketLink(slug, project);
    return { follow: () => open(link), href: hrefOf(link) };
  };
  const list = useDataTable<ScheduleTableRow>({
    columns: scheduleColumns({ now, onEdit: edit, ticketLink: ticket }),
    defaults: { sort: SCHEDULES_VIEW.sort },
    empty: {
      action: (
        <Button onClick={add} variant="outline">
          <PlusIcon /> {schedulesPageText("add")}
        </Button>
      ),
      description: schedulesPageText("emptyDescription"),
      icon: <CalendarClockIcon />,
      title: schedulesPageText("emptyTitle"),
    },
    groups: [{ id: "kind", label: schedulesPageText("kind") }],
    label: schedulesPageText("title"),
    name: "schedules",
    noun: (n) => schedulesPageText("noun", { n }),
    onView,
    rowId: (r) => r.id,
    rowOptions: {
      attention: scheduleAttention,
      current: openRow === null ? null : openRow.id,
      hint: () => schedulesPageText("showPanel"),
      link: (r) => ({ follow: () => show(r.id), href: panel.hrefOf(r.id) }),
      name: (r) => r.label,
    },
    rows,
    toolbarOptions: {
      // On a phone the Filter button folds into View, so the title fits beside the toolbar.
      filterInView: true,
      phoneTool: <AddScheduleItem onAdd={add} />,
      searchLabel: schedulesPageText("search"),
      tools: () => <AddSchedule onAdd={add} />,
    },
    view,
  });
  const selected = adding ? NEW_SCHEDULE_ID : openRow === null ? null : openRow.id;
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={snapshot.vocab}>
      <div className="flex min-h-full flex-col gap-4 tabular-nums">
        <ItemSlot
          close={() => show(null)}
          kind="schedule"
          select={show}
          selected={selected}
          title={adding ? schedulesPageText("newSchedule") : (openRow?.label ?? "")}
        >
          {selected === null ? null : (
            <SchedulePanel
              editing={adding || editing === selected}
              key={`${selected}:${editing === selected}`}
              now={now}
              onClose={() => {
                setEditing(null);
                show(null);
              }}
              onEdit={() => edit(selected)}
              onLeaveEdit={() => setEditing(null)}
              onSaved={(saved) => {
                setEditing(null);
                show(`user:${saved.name}`);
              }}
              ref={peek}
              roles={mine.roles}
              row={openRow}
              settings={{ search: { project, section: "automation" }, to: "/settings" }}
              ticketLink={ticket}
            />
          )}
        </ItemSlot>
        <PageHeader
          headingRef={heading}
          title={schedulesPageText("title")}
          toolbar={list.toolbar}
        />
        {mine.error === null ? null : (
          <Callout title={schedulesPageText("readFailed")} tone="fault">
            {mine.error}{" "}
            <Button onClick={mine.retry} size="xs" variant="outline">
              {schedulesPageText("retry")}
            </Button>
          </Callout>
        )}
        {none ? <NoneOfYours onAdd={add} /> : null}
        {list.body}
      </div>
    </WorkspacePage>
  );
}
