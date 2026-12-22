import type { UserSchedule } from "@overlord/api/client/types.gen";
import { schedulesQuery } from "@overlord/api/schedules";
import fixture from "@overlord/api/testing/fixtures/snapshot.json";
import {
  explained,
  SCHEDULE_ROLES,
  scheduleRun,
  schedulesList,
  userSchedule,
} from "@overlord/api/testing/schedules";
import { snapshotOf } from "@overlord/api/testing/snapshot";
import type { Meta, StoryObj } from "@storybook/react-vite";
import { useQuery } from "@tanstack/react-query";
import { type ComponentProps, useState } from "react";
import { expect, fn, userEvent, waitFor, within } from "storybook/test";
import { BLOCKERS } from "@/features/blockers/fixtures";
import { withPage } from "../../../.storybook/app";
import { withDock, withDockFrame } from "../../../.storybook/dock";
import { HEADER_EDGE_API, withHeaderEdge } from "../../../.storybook/shell";
import { SCHEDULES_VIEW, SchedulesPage } from "./SchedulesPage";

/** 2027-01-15T08:00:30Z: the clock the fixtures' times are written against. */
const NOW = 1_800_000_030_000;

function cron(over: object) {
  return {
    action: "scout.scan",
    args: {},
    created: "2027-01-15T08:00:00Z",
    enabled: true,
    last_run: null,
    last_status: null,
    next_run: null,
    updated: "2027-01-15T08:00:00Z",
    ...over,
  };
}

const SYSTEM = [
  cron({
    last_run: "2027-01-15T07:00:30Z",
    last_status: "ok",
    name: "scout-scan:slack",
    next_run: "2027-01-15T09:00:30Z",
    schedule: "0 * * * *",
  }),
  cron({
    action: "backup.run",
    enabled: false,
    last_run: "2027-01-15T04:17:00Z",
    last_status: "error",
    name: "backup",
    next_run: "2027-01-16T04:17:00Z",
    schedule: "17 4 * * *",
  }),
  cron({
    action: "vigie.sync",
    name: "vigie-sync",
    schedule: "*/15 * * * *",
    next_run: "2027-01-15T08:15:00Z",
  }),
];

const MINE: readonly UserSchedule[] = [
  userSchedule({
    last_run: "2027-01-15T07:00:00Z",
    name: "morning-digest",
    next_run: "2027-01-16T08:00:00Z",
    runs: [
      scheduleRun({
        at: "2027-01-15T07:00:00Z",
        id: 3,
        session: "worker-3",
        ticket: "morning-digest-20270115-0800",
      }),
      scheduleRun({
        at: "2027-01-14T07:00:00Z",
        id: 2,
        session: "worker-2",
        ticket: "morning-digest-20270114-0800",
      }),
    ],
    schedule: "0 8 * * 1-5",
    title: "Morning digest",
  }),
  userSchedule({
    enabled: false,
    model: "mimic/claude-opus-5-5",
    name: "weekly-report",
    profile: "worker",
    repo: "/home/loup/code/work/overlord",
    runs: [
      scheduleRun({
        at: "2027-01-15T07:30:00Z",
        error: "no worker is free: 3 of 3 busy",
        id: 1,
        status: "failed",
      }),
    ],
    schedule: "0 9 * * 1",
    title: "Weekly report",
  }),
  userSchedule({
    enabled: false,
    name: "stale-branches",
    proposed_by: "worker-9",
    schedule: "0 3 * * 0",
    title: "Clean stale branches",
  }),
];

type Props = ComponentProps<typeof SchedulesPage>;

/** The page with its view and its open row held in state, as the route holds them in the URL. */
function Held(props: Props) {
  const [view, setView] = useState(props.view);
  const [shown, show] = useState(props.panel.shown);
  return (
    <SchedulesPage
      {...props}
      onView={setView}
      panel={{ ...props.panel, show, shown }}
      view={view}
    />
  );
}

function WithScheduleQuery(props: Props) {
  const { data } = useQuery(schedulesQuery(props.project));
  return <Held {...props} mine={data ? { ...props.mine, ...data } : props.mine} />;
}

/** The user's own schedules, as the route reads them, or the error it got. */
function mine(schedules: readonly UserSchedule[], error: string | null = null): Props["mine"] {
  return { error, retry: fn(), roles: [...SCHEDULE_ROLES], schedules };
}

/** The panel showing the row `shown`. */
function panelAt(shown: string | null): Props["panel"] {
  return { hrefOf: (id) => `/schedules?schedule=${id}`, show: fn(), shown };
}

const meta = {
  args: {
    hrefOf: () => "#",
    mine: mine(MINE),
    now: NOW,
    onView: fn(),
    open: fn(),
    panel: panelAt(null),
    project: "/test/workspace",
    snapshot: snapshotOf({ ...fixture, crons: SYSTEM }),
    view: SCHEDULES_VIEW,
  },
  component: SchedulesPage,
  decorators: [withPage],
  parameters: {
    api: {
      "GET /api/models": {
        models: ["mimic/claude-haiku-5-5", "mimic/claude-opus-5-5"],
        no_tool_choice: [],
      },
    },
    layout: "fullscreen",
  },
  render: (args) => <Held {...args} />,
  title: "Pages/Schedules/SchedulesPage",
} satisfies Meta<typeof SchedulesPage>;

export default meta;
type Story = StoryObj<typeof meta>;

/** Yours (on, paused with a failed last run, an agent's proposal), then System: the failed rows are attention rows. */
export const Default: Story = {};

/** Nothing of the user's yet: the quiet block with its example and Add schedule, above the System rows. */
export const Empty: Story = { args: { mine: mine([]) } };

/** No row at all: the table's own empty state, with Add schedule. */
export const NoRows: Story = {
  args: { mine: mine([]), snapshot: snapshotOf({ ...fixture, crons: [] }) },
};

/** The user's schedules could not be read: a fault line with Retry; the System rows still draw. */
export const ListError: Story = {
  args: { mine: mine([], "database is locked") },
};

/** A user schedule open as a tab of the right dock. */
export const UserOpen: Story = {
  args: { panel: panelAt("user:morning-digest") },
  decorators: [withDockFrame, withDock],
};

/** An agent's proposal open: Enable first, the note that it waits on the user. */
export const ProposalOpen: Story = {
  args: { panel: panelAt("user:stale-branches") },
  decorators: [withDockFrame, withDock],
};

/** A system row open: read-only, with the way to Settings → Schedules. */
export const SystemOpen: Story = {
  args: { panel: panelAt("system:backup") },
  decorators: [withDockFrame, withDock],
};

/** The page on a phone: Runs, State, Next and Last run on the line under each name. */
export const OnAPhone: Story = { globals: { viewport: { value: "mobile1" } } };

/**
 * Long titles beside an open panel: the table is too narrow for Does, Next and Last run, so they step aside, and Name
 * keeps its floor and wraps by word, never by letter.
 */
export const LongNamesBesidePanel: Story = {
  args: {
    mine: mine([
      userSchedule({
        name: "queue-push",
        schedule: "*/2 * * * *",
        title: "Push the queue every 2 minutes and report what it could not land",
      }),
      userSchedule({ name: "free-disk", schedule: "0 2 * * *", title: "Free Disk Space" }),
    ]),
    panel: panelAt("user:queue-push"),
  },
  decorators: [withDockFrame, withDock],
};

/** The header bar as the shell draws it: the toolbar and Add schedule, then Questions, Blockers and the dock's button. */
export const WithHeaderEdge: Story = {
  decorators: [withHeaderEdge, withDock],
  parameters: {
    api: {
      ...meta.parameters.api,
      ...HEADER_EDGE_API,
      "GET /api/snapshot": { ...fixture, blockers: BLOCKERS },
    },
  },
};

/** The header bar with its edge in the dark theme. */
export const WithHeaderEdgeDark: Story = { ...WithHeaderEdge, globals: { theme: "dark" } };

/** The form for a new schedule open in the dock. */
export const NewOpen: Story = {
  args: { panel: panelAt("new") },
  decorators: [withDockFrame, withDock],
};

const FINISH_CREATION = "story:schedule-creation";

/** The first save gives an open draft its permanent tab while its unsaved text stays intact. */
export const EditedDuringCreation: Story = {
  ...NewOpen,
  parameters: {
    api: () => {
      const created = userSchedule({ name: "new-digest", title: "New digest" });
      let listed = MINE;
      return {
        "GET /api/models": { models: ["mimic/claude-haiku-5-5"], no_tool_choice: [] },
        "GET /api/schedules": () => Response.json(schedulesList(listed)),
        "POST /api/schedules": async (request: Request) => {
          // The story lib predates Promise.withResolvers.
          await new Promise<void>((resolve) => {
            window.addEventListener(FINISH_CREATION, () => resolve(), {
              once: true,
              signal: request.signal,
            });
          });
          listed = [...listed, created];
          return Response.json(created);
        },
        "POST /api/schedules/explain": explained("0 9 * * 1-5", "at 09:00, Monday to Friday"),
      };
    },
  },
  play: async ({ canvasElement }) => {
    const canvas = within(canvasElement);
    const draft = within(await canvas.findByRole("tabpanel", { name: "New schedule" }));
    await userEvent.type(draft.getByLabelText("Title"), "New digest");
    await userEvent.type(draft.getByLabelText("Prompt"), "Summarise the merges.");
    await userEvent.type(draft.getByLabelText("When"), "weekdays at 9");
    await userEvent.click(draft.getByRole("button", { name: "Explain" }));
    const save = draft.getByRole("button", { name: "Save" });
    await waitFor(() => expect(save).toBeEnabled());
    await userEvent.click(save);
    await draft.findByRole("button", { name: "Saving…" });
    await userEvent.type(draft.getByLabelText("Title"), " revised");
    window.dispatchEvent(new Event(FINISH_CREATION));

    await userEvent.click(await canvas.findByRole("button", { name: "Actions for New digest" }));
    const page = within(canvasElement.ownerDocument.body);
    await userEvent.click(await page.findByRole("menuitem", { name: "Edit…" }));
    const editing = within(await canvas.findByRole("tabpanel", { name: "New digest" }));
    await expect(editing.getByLabelText("Title")).toHaveValue("New digest revised");
    await expect(canvas.queryByRole("tab", { name: "New schedule" })).not.toBeInTheDocument();
  },
  render: (args) => <WithScheduleQuery {...args} />,
};
