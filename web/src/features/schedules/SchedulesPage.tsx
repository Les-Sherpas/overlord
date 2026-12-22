import type { ScheduleRole, Snapshot, UserSchedule } from "@overlord/api/client/types.gen";
import { type PanelLink, ticketLink } from "@overlord/core/panel/context";
import {
  NEW_SCHEDULE_ID,
  type ScheduleTableRow,
  scheduleAttention,
  scheduleId,
  scheduleRows,
} from "@overlord/core/schedules/rows";
import {
  createScheduleEditor,
  type ScheduleEditor,
} from "@overlord/core/schedules/useScheduleForm";
import type { View } from "@overlord/core/table/view";
import { CalendarClockIcon, PlusIcon } from "lucide-react";
import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { DropdownMenuItem } from "@/components/atoms/DropdownMenu";
import { Callout } from "@/components/molecules/Callout";
import { PageHeader } from "@/components/organisms/PageHeader";
import { useDockOrNull } from "@/features/dock/DockProvider";
import { useDockSheet } from "@/features/dock/dockSheet";
import { ItemSlot } from "@/features/dock/tabs/ItemSlot";
import { HeaderToolButton } from "@/features/table/HeaderToolButton";
import { usePanelFocus } from "@/features/table/panelParts";
import { useDataTable } from "@/features/table/useDataTable";
import { WorkspacePage } from "@/features/workspace/WorkspacePage";
import type { InAppLink } from "@/lib/links";
import { scheduleColumns } from "./columns";
import { ScheduleEditorContext } from "./ScheduleForm";
import { SchedulePanel } from "./SchedulePanel";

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
  return <HeaderToolButton icon={<PlusIcon />} label="Add schedule" onClick={onAdd} primary />;
}

/** The same action as the View menu's first row, where a phone reaches it; the plus keeps the primary tone. */
function AddScheduleItem({ onAdd }: { readonly onAdd: () => void }) {
  return (
    <DropdownMenuItem onClick={onAdd}>
      <PlusIcon className="text-primary" /> Add schedule…
    </DropdownMenuItem>
  );
}

/** What stands above the System rows while the user has none of their own, with one example of what one says. */
function NoneOfYours({ onAdd }: { readonly onAdd: () => void }) {
  return (
    <div className="flex flex-col items-start gap-2 rounded-xl border border-border bg-card px-4 py-3 text-sm">
      <p>Nothing of yours runs on a timer yet.</p>
      <p className="font-mono text-muted-foreground text-xs">
        every weekday at 9:00 · documentalist · "Summarise yesterday's merged PRs"
      </p>
      <Button onClick={onAdd} variant="outline">
        <PlusIcon /> Add schedule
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
  const openRow = shown === null ? null : (rows.find((r) => r.id === shown) ?? null);
  const adding = shown === NEW_SCHEDULE_ID;
  const selected = adding ? NEW_SCHEDULE_ID : (openRow?.id ?? null);
  const dockItems = useDockOrNull()?.state.items;
  const [editors, setEditors] = useState<ReadonlyMap<string, ScheduleEditor>>(() =>
    adding ? new Map([[NEW_SCHEDULE_ID, createScheduleEditor(null)]]) : new Map(),
  );
  const editor = selected === null ? undefined : editors.get(selected);
  // A save can finish after its form moved out of the selected tab or after its editor was replaced.
  const current = useRef<{
    editors: typeof editors;
    selected: typeof selected;
    show: typeof show;
  } | null>(null);
  useLayoutEffect(() => {
    current.current = { editors, selected, show };
    return () => {
      current.current = null;
    };
  }, [editors, selected, show]);
  useLayoutEffect(() => {
    setEditors((was) => {
      let next: Map<string, ScheduleEditor> | undefined;
      for (const id of was.keys()) {
        if (
          id !== selected &&
          !dockItems?.some((item) => item.kind === "schedule" && item.id === id)
        ) {
          next ??= new Map(was);
          next.delete(id);
        }
      }
      if (selected === NEW_SCHEDULE_ID && !was.has(NEW_SCHEDULE_ID)) {
        next ??= new Map(was);
        next.set(NEW_SCHEDULE_ID, createScheduleEditor(null));
      }
      return next ?? was;
    });
  }, [dockItems, selected]);
  const heading = useRef<HTMLHeadingElement>(null);
  const peek = usePanelFocus({
    drawn: openRow !== null || adding,
    fallback: heading,
    hrefOf: panel.hrefOf,
    sheet: useDockSheet(),
    shown,
  });
  const openEditor = (id: string, schedule: UserSchedule | null) => {
    setEditors((was) => (was.has(id) ? was : new Map(was).set(id, createScheduleEditor(schedule))));
    show(id);
  };
  const add = () => openEditor(NEW_SCHEDULE_ID, null);
  const edit = (id: string) => {
    const row = rows.find((r) => r.id === id);
    if (row?.kind === "user") {
      openEditor(id, row.schedule);
    }
  };
  const discard = (id: string) => {
    setEditors((was) => {
      if (!was.has(id)) {
        return was;
      }
      const next = new Map(was);
      next.delete(id);
      return next;
    });
  };
  const close = () => {
    if (selected !== null) {
      discard(selected);
    }
    show(null);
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
          <PlusIcon /> Add schedule
        </Button>
      ),
      description:
        "Nothing runs on a timer yet. Add a schedule to have a role start work at set times.",
      icon: <CalendarClockIcon />,
      title: "No schedules",
    },
    groups: [{ id: "kind", label: "Kind" }],
    label: "Schedules",
    name: "schedules",
    noun: (n) => (n === 1 ? "schedule" : "schedules"),
    onView,
    rowId: (r) => r.id,
    rowOptions: {
      attention: scheduleAttention,
      current: openRow === null ? null : openRow.id,
      hint: () => "Show its panel",
      link: (r) => ({ follow: () => show(r.id), href: panel.hrefOf(r.id) }),
      name: (r) => r.label,
    },
    rows,
    toolbarOptions: {
      // On a phone the Filter button folds into View, so the title fits beside the toolbar.
      filterInView: true,
      phoneTool: <AddScheduleItem onAdd={add} />,
      searchLabel: "/ search schedules",
      tools: () => <AddSchedule onAdd={add} />,
    },
    view,
  });
  return (
    <WorkspacePage hrefOf={hrefOf} open={open} project={project} vocab={snapshot.vocab}>
      <div className="flex min-h-full flex-col gap-4 tabular-nums">
        <ItemSlot
          close={close}
          kind="schedule"
          select={show}
          selected={selected}
          title={adding ? "New schedule" : (openRow?.label ?? "")}
        >
          {selected === null || (adding && editor === undefined) ? null : (
            <ScheduleEditorContext value={editor}>
              <SchedulePanel
                editing={editor !== undefined}
                key={`${selected}:${editor !== undefined}`}
                now={now}
                onClose={close}
                onEdit={() => edit(selected)}
                onLeaveEdit={() => discard(selected)}
                onSaved={(saved) => {
                  const active = current.current;
                  if (editor === undefined || active?.editors.get(selected) !== editor) {
                    return;
                  }
                  discard(selected);
                  const savedId = scheduleId("user", saved.name);
                  if (active.selected === selected && savedId !== selected) {
                    active.show(savedId);
                  }
                }}
                ref={peek}
                roles={mine.roles}
                row={openRow}
                settings={{ search: { project, section: "automation" }, to: "/settings" }}
                ticketLink={ticket}
              />
            </ScheduleEditorContext>
          )}
        </ItemSlot>
        <PageHeader headingRef={heading} title="Schedules" toolbar={list.toolbar} />
        {mine.error === null ? null : (
          <Callout title="Your schedules could not be read" tone="fault">
            {mine.error}{" "}
            <Button onClick={mine.retry} size="inline" variant="outline">
              Retry
            </Button>
          </Callout>
        )}
        {none ? <NoneOfYours onAdd={add} /> : null}
        {list.body}
      </div>
    </WorkspacePage>
  );
}
