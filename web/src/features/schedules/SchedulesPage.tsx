import type { ScheduleRole, Snapshot, UserSchedule } from "@overlord/api/client/types.gen";
import { type DockItem, itemTabOf } from "@overlord/core/dock/state";
import { type PanelLink, ticketLink } from "@overlord/core/panel/context";
import {
  NEW_SCHEDULE_ID,
  type ScheduleTableRow,
  scheduleAttention,
  scheduleId,
  scheduleRows,
  userRow,
} from "@overlord/core/schedules/rows";
import {
  createScheduleEditor,
  type ScheduleEditor,
} from "@overlord/core/schedules/useScheduleForm";
import type { View } from "@overlord/core/table/view";
import { CalendarClockIcon, PlusIcon } from "lucide-react";
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/atoms/Button";
import { DropdownMenuItem } from "@/components/atoms/DropdownMenu";
import { Callout } from "@/components/molecules/Callout";
import { PageHeader } from "@/components/organisms/PageHeader";
import { type DockApi, useDockOrNull } from "@/features/dock/DockProvider";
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

function scheduleTab(id: string, title: string): DockItem {
  return { channels: [], id, key: itemTabOf("schedule", id), kind: "schedule", title };
}

type OpenEditor = {
  readonly editor?: ScheduleEditor;
  /** The latest acknowledged value of a new schedule, until it appears in the list. */
  readonly awaitingList: { readonly schedule: UserSchedule; readonly order: number } | null;
};

function openDraft(
  schedule: UserSchedule | null,
  acknowledge: Parameters<typeof createScheduleEditor>[1],
): OpenEditor {
  return { awaitingList: null, editor: createScheduleEditor(schedule, acknowledge) };
}

function awaitingCreatedRow(entry: OpenEditor | undefined) {
  return entry?.awaitingList ? userRow(entry.awaitingList.schedule) : null;
}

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
  const dock = useDockOrNull();
  const dockItems = dock?.state.items;
  const current = useRef<{
    dock: DockApi | null;
    editors: ReadonlyMap<string, OpenEditor>;
    selected: string | null;
    show: typeof show;
  } | null>(null);
  // Bridge the render between the dock changing identities and the route committing the new URL.
  const [promoted, setPromoted] = useState<string | null>(null);
  const acknowledgeUpdate = useCallback((saved: UserSchedule, order: number) => {
    const id = scheduleId("user", saved.name);
    setEditors((was) => {
      const entry = was.get(id);
      // A late reply cannot replace a newer acknowledged write or a row already seen in the list.
      if (!entry?.awaitingList || entry.awaitingList.order > order) {
        return was;
      }
      return new Map(was).set(id, { ...entry, awaitingList: { schedule: saved, order } });
    });
  }, []);
  const acknowledge = useCallback(
    (saved: UserSchedule, editor: ScheduleEditor, created: boolean, order: number) => {
      if (!created) {
        acknowledgeUpdate(saved, order);
        return;
      }
      const id = scheduleId("user", saved.name);
      const active = current.current;
      const key = itemTabOf("schedule", NEW_SCHEDULE_ID);
      if (
        active?.editors.get(NEW_SCHEDULE_ID)?.editor !== editor ||
        (active.dock !== null && !active.dock.state.items.some((item) => item.key === key))
      ) {
        return;
      }
      setEditors((was) => {
        if (was.get(NEW_SCHEDULE_ID)?.editor !== editor) {
          return was;
        }
        const next = new Map(was);
        next.delete(NEW_SCHEDULE_ID);
        return next.set(id, { awaitingList: { schedule: saved, order }, editor });
      });
      active.dock?.items.replace(key, scheduleTab(id, saved.title));
      if (active.selected === NEW_SCHEDULE_ID) {
        setPromoted(id);
        active.show(id);
      }
    },
    [acknowledgeUpdate],
  );
  const [editors, setEditors] = useState<ReadonlyMap<string, OpenEditor>>(() =>
    shown === NEW_SCHEDULE_ID
      ? new Map([[NEW_SCHEDULE_ID, openDraft(null, acknowledge)]])
      : new Map(),
  );
  const rows = scheduleRows(snapshot.crons, mine.schedules);
  const none = mine.schedules.length === 0 && mine.error === null && rows.length > 0;
  const id = shown === NEW_SCHEDULE_ID ? (promoted ?? shown) : shown;
  const entry = id === null ? undefined : editors.get(id);
  const editor = entry?.editor;
  const openRow = rows.find((row) => row.id === id) ?? awaitingCreatedRow(entry);
  const adding = id === NEW_SCHEDULE_ID;
  const selected = adding ? NEW_SCHEDULE_ID : (openRow?.id ?? null);
  useLayoutEffect(() => {
    current.current = { dock, editors, selected, show };
    return () => {
      current.current = null;
    };
  }, [dock, editors, selected, show]);
  useLayoutEffect(() => {
    if (shown !== NEW_SCHEDULE_ID) {
      setPromoted(null);
    }
  }, [shown]);
  useLayoutEffect(() => {
    for (const { awaitingList, editor } of editors.values()) {
      if (awaitingList !== null && editor !== undefined) {
        const listed = mine.schedules.find(({ name }) => name === awaitingList.schedule.name);
        editor.rebaseEnabled((listed ?? awaitingList.schedule).enabled);
      }
    }
  }, [editors, mine.schedules]);
  useLayoutEffect(() => {
    setEditors((was) => {
      let next: Map<string, OpenEditor> | undefined;
      for (const [id, entry] of was) {
        if (
          id !== selected &&
          !dockItems?.some((item) => item.kind === "schedule" && item.id === id)
        ) {
          next ??= new Map(was);
          next.delete(id);
          continue;
        }
        const awaitingList = entry.awaitingList;
        if (
          awaitingList !== null &&
          mine.schedules.some(({ name }) => name === awaitingList.schedule.name)
        ) {
          next ??= new Map(was);
          if (entry.editor === undefined) {
            next.delete(id);
          } else {
            next.set(id, { ...entry, awaitingList: null });
          }
        }
      }
      if (selected === NEW_SCHEDULE_ID && !was.has(NEW_SCHEDULE_ID)) {
        next ??= new Map(was);
        next.set(NEW_SCHEDULE_ID, openDraft(null, acknowledge));
      }
      return next ?? was;
    });
  }, [acknowledge, dockItems, mine.schedules, selected]);
  const heading = useRef<HTMLHeadingElement>(null);
  const peek = usePanelFocus({
    drawn: openRow !== null || adding,
    fallback: heading,
    hrefOf: panel.hrefOf,
    sheet: useDockSheet(),
    shown,
  });
  const openEditor = (id: string, schedule: UserSchedule | null) => {
    setEditors((was) => {
      const currentEntry = was.get(id);
      if (currentEntry?.editor !== undefined) {
        return was;
      }
      return new Map(was).set(id, {
        ...openDraft(schedule, acknowledge),
        awaitingList: currentEntry?.awaitingList ?? null,
      });
    });
    if (id === selected) {
      // The URL already names this row; explicitly reveal it if the dock is folded or another tool shows.
      dock?.items.open(scheduleTab(id, schedule?.title ?? "New schedule"));
    } else {
      show(id);
    }
  };
  const add = () => {
    setPromoted(null);
    openEditor(NEW_SCHEDULE_ID, null);
  };
  const edit = (id: string) => {
    const row = rows.find((r) => r.id === id) ?? awaitingCreatedRow(editors.get(id));
    if (row?.kind === "user") {
      openEditor(id, row.schedule);
    }
  };
  const discard = (id: string, expected: ScheduleEditor | undefined) => {
    setEditors((was) => {
      const entry = was.get(id);
      if (expected === undefined || entry?.editor !== expected) {
        return was;
      }
      const next = new Map(was);
      if (entry.awaitingList === null) {
        next.delete(id);
      } else {
        next.set(id, { awaitingList: entry.awaitingList });
      }
      return next;
    });
  };
  const forgetEditor = (id: string) => {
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
      forgetEditor(selected);
    }
    show(null);
  };
  const closeDeleted = (id: string) => {
    const active = current.current;
    if (active === null) {
      return;
    }
    forgetEditor(id);
    if (active.dock !== null) {
      active.dock.items.close(itemTabOf("schedule", id));
    } else if (active.selected === id) {
      active.show(null);
    }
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
          replaces={promoted !== null && promoted === selected ? NEW_SCHEDULE_ID : undefined}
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
                onDeleted={() => closeDeleted(selected)}
                onEdit={() => edit(selected)}
                onLeaveEdit={() => discard(selected, editor)}
                onSaved={(saved) => discard(scheduleId("user", saved.name), editor)}
                onToggled={acknowledgeUpdate}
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
